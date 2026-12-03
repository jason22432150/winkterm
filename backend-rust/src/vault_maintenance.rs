//! Offline, atomic vault maintenance. Only the CLI may invoke rotation;
//! no HTTP endpoint or live process may replace its active master key.
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions, TryLockError},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use crate::{vault::{CredentialInfo, VaultKey}, vault_key_source::VaultKeySource};

/// Cooperative per-database process lock. Never remove the sidecar while
/// a process is running: the lock belongs to the opened file, not its name.
/// Use a trusted local directory, a single canonical database path and
/// updated WinkTerm binaries; older processes do not honor this protocol.
pub struct DatabaseLock { _file: File }

impl Drop for DatabaseLock {
    fn drop(&mut self) {
        // On Unix a concurrently spawned child may briefly inherit the open
        // file description before exec closes its descriptors. Explicitly
        // release the lock rather than relying solely on the last close.
        // The file still closes if unlock fails; never unlink the sidecar.
        let _ = self._file.unlock();
    }
}

impl DatabaseLock {
    pub fn verify_storage(path: &Path) -> Result<()> {
        #[cfg(windows)]
        crate::vault_windows_acl::verify_database_storage(path)?;
        #[cfg(not(windows))]
        let _ = path;
        Ok(())
    }

    pub fn acquire(path: &Path) -> Result<Self> {
        if path.as_os_str().is_empty() || path == Path::new(":memory:") {
            bail!("A persistent database path is required");
        }
        Self::verify_storage(path)?;
        let canonical = match std::fs::canonicalize(path) {
            Ok(path) => path,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let parent = path.parent().filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."));
                let name = path.file_name().context("Database filename required")?;
                std::fs::canonicalize(parent)?.join(name)
            }
            Err(error) => return Err(error.into()),
        };
        let mut sidecar = canonical.into_os_string();
        sidecar.push(".winkterm.lock");
        let sidecar = PathBuf::from(sidecar);
        match std::fs::symlink_metadata(&sidecar) {
            Ok(meta) if !meta.is_file() || meta.file_type().is_symlink() => {
                bail!("Database lock must be a regular non-symlink file");
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&sidecar).context("Cannot open database process lock")?;
        if !file.metadata()?.is_file() { bail!("Invalid database process lock"); }
        #[cfg(windows)]
        crate::vault_windows_acl::verify_private_file(&file)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file }),
            Err(TryLockError::WouldBlock) => bail!("Database is in use by another WinkTerm process; stop it before maintenance"),
            Err(TryLockError::Error(error)) => Err(error).context("Cannot acquire database process lock"),
        }
    }
}

struct Envelope {
    info: CredentialInfo,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
}

fn next_record(db: &Connection, previous: Option<&str>) -> Result<Option<Envelope>> {
    // Keyset iteration retains only one encrypted record in memory at a time.
    Ok(db.query_row(
        "SELECT id,owner_id,label,host,port,username,auth_type,nonce,ciphertext
         FROM ssh_saved_credentials WHERE (?1 IS NULL OR id > ?1)
         ORDER BY id LIMIT 1",
        [previous], |row| Ok(Envelope {
            info: CredentialInfo {
                id: row.get(0)?, owner_id: row.get(1)?, label: row.get(2)?,
                host: row.get(3)?, port: row.get(4)?, username: row.get(5)?,
                auth_type: row.get(6)?,
            },
            nonce: row.get(7)?, ciphertext: row.get(8)?,
        }),
    ).optional()?)
}

fn verify_records(db: &Connection, key: &VaultKey) -> Result<usize> {
    let mut previous = None;
    let mut count = 0usize;
    while let Some(record) = next_record(db, previous.as_deref())? {
        key.open(&record.info, &record.nonce, &record.ciphertext)
            .map_err(|_| anyhow::anyhow!("Vault verification failed: wrong key or damaged record"))?;
        previous = Some(record.info.id);
        count += 1;
    }
    count += crate::vault::verify_ai_keys(db, key)?;
    Ok(count)
}

fn rotate(db: &mut Connection, old: &VaultKey, new: &VaultKey) -> Result<usize> {
    rotate_transaction(db, old, new, |_| Ok(()))
}

// A private observer supports deterministic crash testing of the real
// transaction; the production caller always supplies a no-op. No CLI,
// environment variable or network request can enable fault injection.
fn rotate_transaction(
    db: &mut Connection, old: &VaultKey, new: &VaultKey,
    mut after_update: impl FnMut(usize) -> Result<()>,
) -> Result<usize> {
    if old.same_key(new) { bail!("Replacement master key must differ from the current key"); }
    // FULL ensures the rotation uses durable SQLite commit semantics even
    // if a previous connection configured a weaker synchronous setting.
    db.execute_batch("PRAGMA synchronous = FULL;")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let expected = verify_records(&tx, old)?;
    if expected == 0 {
        bail!("Empty vault cannot authenticate its current master key; rotation refused");
    }
    let mut previous = None;
    let mut count = 0usize;
    while let Some(record) = next_record(&tx, previous.as_deref())? {
        let secret = old.open(&record.info, &record.nonce, &record.ciphertext)
            .map_err(|_| anyhow::anyhow!("Current master key cannot authenticate vault record"))?;
        let (nonce, ciphertext) = new.seal(&record.info, &secret)?;
        if tx.execute(
            "UPDATE ssh_saved_credentials SET nonce=?1,ciphertext=?2 WHERE id=?3",
            params![&nonce[..], ciphertext, &record.info.id],
        )? != 1 {
            bail!("Vault record disappeared during rotation");
        }
        previous = Some(record.info.id);
        count += 1;
        after_update(count)?;
    }
    for record in crate::vault::ai_key_records(&tx)? {
        let secret = old.open_ai_key(&record.info, &record.nonce, &record.ciphertext)?;
        let (nonce, ciphertext) = new.seal_ai_key(&record.info, secret.as_str())?;
        if tx.execute("UPDATE ai_provider_keys SET nonce=?1,ciphertext=?2 WHERE id=?3",
            params![&nonce[..],ciphertext,record.info.id])? != 1 {
            bail!("AI vault record disappeared during rotation");
        }
        count += 1;
        after_update(count)?;
    }
    if count != expected || verify_records(&tx, new)? != expected {
        bail!("Vault rotation verification failed; transaction rolled back");
    }
    tx.execute("INSERT INTO audit_log(action,outcome) VALUES ('vault.rotate','success')", [])?;
    tx.commit()?;
    Ok(count)
}

fn existing_database(path: &Path) -> Result<PathBuf> {
    let path = std::fs::canonicalize(path).context("Maintenance requires an existing database")?;
    if !path.is_file() { bail!("Maintenance requires a regular database file"); }
    Ok(path)
}


fn validate_snapshot(db: &Connection, key: &VaultKey) -> Result<usize> {
    // SQLite integrity is structural, not cryptographic authentication of
    // the entire database. AES-GCM authenticates each SSH and AI envelope.
    db.execute_batch("PRAGMA trusted_schema = OFF;")?;
    let integrity: String = db.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if integrity != "ok" { bail!("SQLite backup integrity check failed"); }
    let schema: (i64, Option<i64>, Option<i64>) = db.query_row(
        "SELECT COUNT(*), MIN(version), MAX(version) FROM schema_meta",
        [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).context("Missing or invalid WinkTerm schema metadata")?;
    if schema != (1, Some(1), Some(1)) {
        bail!("Unsupported WinkTerm backup schema version");
    }
    for table in ["ai_routes", "ssh_host_keys", "sftp_upload_checkpoints",
        "ssh_saved_credentials", "api_token_overrides", "audit_log"] {
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)",
            [table], |row| row.get(0),
        )?;
        if !exists { bail!("Incomplete WinkTerm backup schema"); }
    }
    let count = verify_records(db, key)?;
    if count == 0 { bail!("Empty vault cannot authenticate a master key"); }
    Ok(count)
}

fn absent(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => bail!("Destination or SQLite sidecar already exists; refusing overwrite"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).context("Cannot inspect snapshot destination"),
    }
}

fn ensure_new_destination(path: &Path) -> Result<()> {
    absent(path)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut name = path.as_os_str().to_os_string();
        name.push(suffix);
        absent(Path::new(&name))?;
    }
    Ok(())
}

struct SnapshotStage(PathBuf);
impl Drop for SnapshotStage {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

// The archive format is deliberately bounded and one-shot authenticated.
// Header: 8-byte magic/version, 8-byte BE plaintext length, 12-byte nonce.
// The entire header is AAD, followed by ciphertext and the 16-byte GCM tag.
const ARCHIVE_MAGIC: &[u8; 8] = b"WINKBK01";
const ARCHIVE_HEADER: usize = 28;
const ARCHIVE_TAG: usize = 16;
const MAX_SNAPSHOT_BYTES: usize = 64 * 1024 * 1024;

fn destination_path(destination: &Path) -> Result<PathBuf> {
    let name = destination.file_name().context("Snapshot destination filename required")?;
    let parent = destination.parent().filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Ok(std::fs::canonicalize(parent)
        .context("Snapshot destination directory must exist")?.join(name))
}

fn new_stage(parent: &Path) -> Result<SnapshotStage> {
    let stage_path = parent.join(format!(".winkterm-snapshot-{}", uuid::Uuid::new_v4()));
    #[cfg(windows)]
    crate::vault_windows_acl::create_private_directory(&stage_path)?;
    #[cfg(not(windows))]
    {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&stage_path)?;
    }
    Ok(SnapshotStage(stage_path))
}

fn private_file(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    #[cfg(windows)]
    crate::vault_windows_acl::verify_private(path, false)?;
    Ok(file)
}

fn standalone_snapshot(image: &Path, key: &VaultKey) -> Result<usize> {
    let snapshot = Connection::open_with_flags(image, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let count = validate_snapshot(&snapshot, key)?;
    let journal: String = snapshot.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
    if journal.eq_ignore_ascii_case("wal") {
        bail!("Snapshot must be a standalone non-WAL database");
    }
    Ok(count)
}

fn create_snapshot(source: &Path, image: &Path, key: &VaultKey) -> Result<usize> {
    let source_db = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let expected = validate_snapshot(&source_db, key)?;
    // VACUUM INTO accepts an empty existing file.
    drop(private_file(image)?);
    let sqlite_path = image.to_str().context("Snapshot path must be valid UTF-8")?;
    source_db.execute("VACUUM INTO ?1", [sqlite_path])
        .context("Cannot create a consistent SQLite snapshot")?;
    drop(source_db);
    if standalone_snapshot(image, key)? != expected {
        bail!("Snapshot credential count changed");
    }
    Ok(expected)
}

fn publish_snapshot(image: &Path, destination: &Path) -> Result<()> {
    #[cfg(windows)]
    crate::vault_windows_acl::verify_private(image, false)?;
    OpenOptions::new().read(true).write(true).open(image)?.sync_all()?;
    ensure_new_destination(destination)?;
    std::fs::hard_link(image, destination)
        .context("Cannot publish snapshot without overwriting; use a local filesystem supporting hard links")?;
    #[cfg(unix)]
    File::open(destination.parent().context("Destination directory required")?)?.sync_all()
        .context("Snapshot was published, but directory sync failed; verify it before use")?;
    Ok(())
}


fn mark_restored(image: &Path, key: &VaultKey) -> Result<()> {
    let mut db = Connection::open_with_flags(image, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL;")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS vault_recovery_state (
        singleton INTEGER PRIMARY KEY CHECK(singleton=1),
        pending INTEGER NOT NULL CHECK(pending IN (0,1))
    );
    INSERT INTO vault_recovery_state(singleton,pending) VALUES (1,1)
        ON CONFLICT(singleton) DO UPDATE SET pending=1;")?;
    tx.execute("INSERT INTO audit_log(action,outcome) VALUES ('vault.restore','quarantined')", [])?;
    tx.commit()?;
    drop(db);
    standalone_snapshot(image, key)?;
    Ok(())
}

// Only trusted local operators may acknowledge the recovery policy. A
// snapshot cannot establish whether a token issued after it was compromised.
// Require a new admin identity and externally provisioned fresh random token;
// revoke all known snapshot identities, rather than trusting old overrides.
fn activate_recovery(path: &Path, key: &VaultKey) -> Result<()> {
    use crate::config::{Config, Role};
    let cfg = Config::from_env()?;
    let accounts = cfg.rbac_accounts.as_ref().context("Recovery requires explicit RBAC configuration")?;
    if accounts.len() != 1 || accounts[0].role != Role::Admin || !cfg.access_key.is_empty() {
        bail!("Recovery requires exactly one newly provisioned RBAC administrator and no legacy global key");
    }
    let admin = &accounts[0];
    let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    validate_snapshot(&tx, key)?;
    let state: (i64, Option<i64>) = tx.query_row(
        "SELECT COUNT(*), MIN(CASE WHEN singleton=1 THEN pending ELSE -1 END) FROM vault_recovery_state",
        [], |r| Ok((r.get(0)?, r.get(1)?)),
    ).context("Recovery activation requires a quarantined restored database")?;
    if state != (1, Some(1)) { bail!("Recovery activation requires a pending restored database"); }
    let used: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM api_token_overrides WHERE user_id=?1 OR token_sha256=?2)
          OR EXISTS(SELECT 1 FROM ssh_saved_credentials WHERE owner_id=?1)
          OR EXISTS(SELECT 1 FROM sftp_upload_checkpoints WHERE owner_id=?1)",
        params![&admin.id, &admin.token_hash[..]], |r| r.get(0),
    )?;
    if used { bail!("Recovery administrator identity or token is already present in the snapshot"); }
    // Preserve historical owner IDs, encrypted secrets, model routes and
    // audit records. Invalidate all known old authorization and remote trust.
    tx.execute_batch("UPDATE api_token_overrides SET revoked=1, token_sha256=NULL;
        INSERT OR IGNORE INTO api_token_overrides(user_id,token_sha256,revoked)
            SELECT DISTINCT owner_id,NULL,1 FROM ssh_saved_credentials;
        INSERT OR IGNORE INTO api_token_overrides(user_id,token_sha256,revoked)
            SELECT DISTINCT owner_id,NULL,1 FROM sftp_upload_checkpoints;
        DELETE FROM ssh_host_keys;
        DELETE FROM sftp_upload_checkpoints;")?;
    tx.execute("INSERT INTO api_token_overrides(user_id,token_sha256,revoked) VALUES (?1,?2,0)",
        params![&admin.id, &admin.token_hash[..]])?;
    tx.execute("UPDATE vault_recovery_state SET pending=0 WHERE singleton=1 AND pending=1", [])?;
    tx.execute("INSERT INTO audit_log(action,outcome) VALUES ('vault.recovery.activate','success')", [])?;
    tx.commit()?;
    Ok(())
}

fn copy_verified_snapshot(source: &Path, destination: &Path, key: &VaultKey, restoring: bool) -> Result<usize> {
    let destination = destination_path(destination)?;
    if source == destination { bail!("Source and destination must differ"); }
    ensure_new_destination(&destination)?;
    let _destination_lock = DatabaseLock::acquire(&destination)?;
    ensure_new_destination(&destination)?;
    let stage = new_stage(destination.parent().context("Destination directory required")?)?;
    let image = stage.0.join("snapshot.sqlite3");
    let count = create_snapshot(source, &image, key)?;
    if restoring { mark_restored(&image, key)?; }
    publish_snapshot(&image, &destination)?;
    Ok(count)
}

/// Keep the source read transaction pinned while copying committed pages,
/// including WAL, into an in-memory database. Check the page count before
/// allocating the copy; the source must be offline under the process lock.
fn memory_snapshot(source: &Path, key: &VaultKey) -> Result<(zeroize::Zeroizing<Vec<u8>>, usize)> {
    use rusqlite::{backup::{Backup, StepResult}, MAIN_DB};
    let source_db = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    source_db.execute_batch("PRAGMA temp_store=MEMORY; PRAGMA trusted_schema=OFF;")?;
    let tx = source_db.unchecked_transaction()?;
    let pages = tx.query_row("PRAGMA page_count", [], |row| crate::storage::nonnegative_integer(row, 0))?;
    let page_size = tx.query_row("PRAGMA page_size", [], |row| crate::storage::nonnegative_integer(row, 0))?;
    let size = pages.checked_mul(page_size).context("Snapshot size overflow")?;
    if size == 0 || size > MAX_SNAPSHOT_BYTES as u64 {
        bail!("Encrypted backup exceeds the supported 64 MiB snapshot limit or is empty");
    }
    let count = validate_snapshot(&tx, key)?;
    let mut memory = Connection::open_in_memory()?;
    memory.execute_batch("PRAGMA temp_store=MEMORY; PRAGMA trusted_schema=OFF;")?;
    memory.pragma_update(None, "page_size", i64::try_from(page_size)?)?;
    {
        let copy = Backup::new(&tx, &mut memory)?;
        if !matches!(copy.step(-1)?, StepResult::Done) {
            bail!("Offline SQLite backup did not finish; stop all database writers");
        }
    }
    tx.commit()?;
    let data = memory.serialize(MAIN_DB)?;
    if data.len() as u64 != size || data.len() < 100 {
        bail!("Unexpected in-memory SQLite snapshot size");
    }
    let mut bytes = zeroize::Zeroizing::new(data.to_vec());
    drop(data);
    // SQLite deserialize cannot open a WAL-mode image. Its documented
    // conversion changes the read/write format bytes to rollback mode;
    // all committed pages are already included by the Backup API.
    if bytes[18] == 2 && bytes[19] == 2 {
        bytes[18] = 1;
        bytes[19] = 1;
    }
    if validate_memory_snapshot(&bytes, key)? != count {
        bail!("Snapshot credential count changed");
    }
    Ok((bytes, count))
}

/// Validate an authenticated standalone image without writing it to disk.
/// SQLite borrows a padded, zeroizing buffer until the connection closes.
fn validate_memory_snapshot(bytes: &[u8], key: &VaultKey) -> Result<usize> {
    use rusqlite::ffi;
    if bytes.len() < 100 || bytes.len() > MAX_SNAPSHOT_BYTES
        || &bytes[..16] != b"SQLite format 3\0" || bytes[18] != 1 || bytes[19] != 1
    {
        bail!("Invalid standalone SQLite archive image");
    }
    let len = bytes.len();
    // SQLite recommends padding untrusted images by at least 20 bytes.
    let mut buffer = zeroize::Zeroizing::new(vec![0u8; len + 32]);
    buffer[..len].copy_from_slice(bytes);
    let db = Connection::open_in_memory()?;
    db.execute_batch("PRAGMA temp_store=MEMORY; PRAGMA trusted_schema=OFF;")?;
    // SAFETY: SQLite borrows this allocation with READONLY, without
    // FREEONCLOSE or RESIZEABLE. The buffer has sufficient initialized
    // capacity, never moves/resizes, and outlives db (including errors).
    let rc = unsafe {
        ffi::sqlite3_deserialize(
            db.handle(), c"main".as_ptr(), buffer.as_mut_ptr(),
            len as i64, buffer.len() as i64, ffi::SQLITE_DESERIALIZE_READONLY,
        )
    };
    if rc != ffi::SQLITE_OK { bail!("Cannot open authenticated SQLite archive image"); }
    let count = validate_snapshot(&db, key)?;
    drop(db);
    Ok(count)
}

fn encrypt_archive(plaintext: &[u8], output: &Path, backup_key: &VaultKey) -> Result<()> {
    use aes_gcm::aead::{Aead, AeadCore, OsRng, Payload};
    use aes_gcm::Aes256Gcm;
    let size = plaintext.len() as u64;
    if size == 0 || size > MAX_SNAPSHOT_BYTES as u64 {
        bail!("Encrypted backup exceeds the supported 64 MiB snapshot limit or is empty");
    }
    let cipher = backup_key.backup_cipher()?;
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let mut header = [0u8; ARCHIVE_HEADER];
    header[..8].copy_from_slice(ARCHIVE_MAGIC);
    header[8..16].copy_from_slice(&size.to_be_bytes());
    header[16..].copy_from_slice(&nonce);
    let ciphertext = cipher.encrypt(&nonce, Payload { msg: plaintext, aad: &header })
        .map_err(|_| anyhow::anyhow!("Backup archive encryption failed"))?;
    let mut file = private_file(output)?;
    file.write_all(&header)?;
    file.write_all(&ciphertext)?;
    file.sync_all()?;
    Ok(())
}

fn decrypt_archive(source: &Path, backup_key: &VaultKey) -> Result<zeroize::Zeroizing<Vec<u8>>> {
    use aes_gcm::{aead::{Aead, Payload}, Nonce};
    let mut file = File::open(source)?;
    let mut header = [0u8; ARCHIVE_HEADER];
    file.read_exact(&mut header).context("Truncated backup archive header")?;
    if &header[..8] != ARCHIVE_MAGIC { bail!("Unsupported encrypted backup format"); }
    let size = u64::from_be_bytes(header[8..16].try_into()?);
    if size == 0 || size > MAX_SNAPSHOT_BYTES as u64 {
        bail!("Invalid encrypted backup length");
    }
    let expected = ARCHIVE_HEADER as u64 + size + ARCHIVE_TAG as u64;
    if file.metadata()?.len() != expected { bail!("Encrypted backup length mismatch"); }
    let mut ciphertext = vec![0u8; size as usize + ARCHIVE_TAG];
    file.read_exact(&mut ciphertext).context("Truncated backup archive")?;
    let mut extra = [0u8; 1];
    if file.read(&mut extra)? != 0 { bail!("Encrypted backup has trailing bytes"); }
    let cipher = backup_key.backup_cipher()?;
    // No plaintext is written or parsed before the whole archive authenticates.
    let plaintext = cipher.decrypt(Nonce::from_slice(&header[16..]), Payload {
        msg: &ciphertext, aad: &header,
    }).map_err(|_| anyhow::anyhow!("Backup archive authentication failed"))?;
    Ok(zeroize::Zeroizing::new(plaintext))
}

fn archive_backup(source: &Path, destination: &Path, key: &VaultKey, backup_key: &VaultKey) -> Result<usize> {
    archive_backup_observed(source, destination, key, backup_key, |_| Ok(()))
}

fn archive_backup_observed(source: &Path, destination: &Path, key: &VaultKey, backup_key: &VaultKey,
    mut before_publish: impl FnMut(&Path) -> Result<()>) -> Result<usize> {
    let destination = destination_path(destination)?;
    ensure_new_destination(&destination)?;
    let _lock = DatabaseLock::acquire(&destination)?;
    ensure_new_destination(&destination)?;
    let stage = new_stage(destination.parent().context("Destination directory required")?)?;
    let archive = stage.0.join("snapshot.wkb");
    let (image, count) = memory_snapshot(source, key)?;
    encrypt_archive(&image, &archive, backup_key)?;
    // Only the encrypted archive is staged on disk.
    let plaintext = decrypt_archive(&archive, backup_key)?;
    if plaintext.as_slice() != image.as_slice() { bail!("Backup archive round-trip mismatch"); }
    drop(image);
    drop(plaintext);
    before_publish(&archive)?;
    publish_snapshot(&archive, &destination)?;
    Ok(count)
}

fn archive_restore(source: &Path, destination: Option<&Path>, key: &VaultKey, backup_key: &VaultKey) -> Result<usize> {
    archive_restore_observed(source, destination, key, backup_key, |_| Ok(()))
}

// Only tests supply an observer. Production cannot pause or inject errors
// through an environment variable, CLI option, or network request.
fn archive_restore_observed(source: &Path, destination: Option<&Path>, key: &VaultKey,
    backup_key: &VaultKey, mut before_publish: impl FnMut(&Path) -> Result<()>) -> Result<usize> {
    let destination = destination.map(destination_path).transpose()?;
    let _lock = if let Some(path) = &destination {
        ensure_new_destination(path)?;
        let lock = DatabaseLock::acquire(path)?;
        ensure_new_destination(path)?;
        Some(lock)
    } else { None };
    let plaintext = decrypt_archive(source, backup_key)?;
    let count = validate_memory_snapshot(&plaintext, key)?;
    // Verification needs no plaintext staging directory at all. Only a
    // requested restore creates the actual quarantined database on disk.
    if let Some(path) = &destination {
        let stage = new_stage(path.parent().context("Destination directory required")?)?;
        let image = stage.0.join("snapshot.sqlite3");
        {
            let mut file = private_file(&image)?;
            file.write_all(&plaintext)?;
            file.sync_all()?;
        }
        drop(plaintext);
        mark_restored(&image, key)?;
        before_publish(&image)?;
        publish_snapshot(&image, path)?;
    }
    Ok(count)
}

pub fn run_cli(args: &[OsString]) -> Result<()> {
    if args.len() == 3 && args[0] == OsStr::new("vault-init-private-dir")
        && args[1] == OsStr::new("--output") {
        #[cfg(windows)]
        {
            let path = destination_path(Path::new(&args[2]))?;
            crate::vault_windows_acl::create_private_directory(&path)?;
            println!("Private Windows storage directory created");
            return Ok(());
        }
        #[cfg(not(windows))]
        bail!("vault-init-private-dir is Windows-only; use an owner-only Unix directory");
    }
    let verify = args.len() == 1 && args[0] == OsStr::new("vault-verify");
    let rotation = args.len() == 2 && args[0] == OsStr::new("vault-rotate")
        && args[1] == OsStr::new("--confirm-offline");
    let backup = args.len() == 3 && args[0] == OsStr::new("vault-backup")
        && args[1] == OsStr::new("--output");
    let restore = args.len() == 4 && args[0] == OsStr::new("vault-restore")
        && args[1] == OsStr::new("--output") && args[3] == OsStr::new("--confirm-offline");
    let sealed_backup = args.len() == 3 && args[0] == OsStr::new("vault-backup-encrypted")
        && args[1] == OsStr::new("--output");
    let sealed_verify = args.len() == 1 && args[0] == OsStr::new("vault-verify-encrypted");
    let sealed_restore = args.len() == 4 && args[0] == OsStr::new("vault-restore-encrypted")
        && args[1] == OsStr::new("--output") && args[3] == OsStr::new("--confirm-offline");
    let activate = args.len() == 2 && args[0] == OsStr::new("vault-recovery-activate")
        && args[1] == OsStr::new("--confirm-fresh-admin-reset-trust");
    if !verify && !rotation && !backup && !restore && !sealed_backup && !sealed_verify && !sealed_restore && !activate {
        bail!("Usage: winkterm-rust [vault-verify | vault-rotate --confirm-offline | vault-backup --output PATH | vault-restore --output PATH --confirm-offline | vault-backup-encrypted --output PATH | vault-verify-encrypted | vault-restore-encrypted --output PATH --confirm-offline | vault-recovery-activate --confirm-fresh-admin-reset-trust]");
    }
    let path = std::env::var_os("WINKTERM_DB_PATH")
        .context("Maintenance requires explicit WINKTERM_DB_PATH")?;
    DatabaseLock::verify_storage(Path::new(&path))?;
    let path = existing_database(Path::new(&path))?;
    let _lock = DatabaseLock::acquire(&path)?;
    let old = VaultKeySource::from_env()?.context("Configure the current master key source")?.load()?;
    if activate {
        activate_recovery(&path, &old)?;
        println!("Vault recovery activated; old known accounts revoked, host trust and upload checkpoints reset");
        return Ok(());
    }
    if sealed_backup || sealed_verify || sealed_restore {
        let archive_key = VaultKeySource::backup_from_env()?
            .context("Configure a dedicated backup key source")?.load()?;
        if old.same_key(&archive_key) { bail!("Backup key must differ from the SSH vault master key"); }
        if sealed_backup {
            let count = archive_backup(&path, Path::new(&args[2]), &old, &archive_key)?;
            println!("Encrypted vault backup created: {count} credential(s)");
        } else {
            let destination = if sealed_restore { Some(Path::new(&args[2])) } else { None };
            let count = archive_restore(&path, destination, &old, &archive_key)?;
            if sealed_restore {
                println!("Encrypted vault restored to new database: {count} credential(s); recovery quarantined");
            } else {
                println!("Encrypted vault verification succeeded: {count} credential(s)");
            }
        }
        return Ok(());
    }
    if verify {
        let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let count = validate_snapshot(&db, &old)?;
        println!("Vault verification succeeded: {count} credential(s)");
        return Ok(());
    }
    if backup || restore {
        let count = copy_verified_snapshot(&path, Path::new(&args[2]), &old, restore)?;
        if backup {
            println!("Vault backup created: {count} credential(s)");
        } else {
            println!("Vault restored to new database: {count} credential(s); recovery quarantined");
        }
        return Ok(());
    }
    let new = VaultKeySource::replacement_from_env()?
        .context("Configure a distinct replacement master key source")?.load()?;
    // No CREATE flag, schema migration or HTTP server in maintenance mode.
    let mut db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let count = rotate(&mut db, &old, &new)?;
    println!("Vault rotation committed: {count} credential(s)");
    println!("Keep both keys securely backed up. Select the replacement source before restarting.");
    Ok(())
}

#[cfg(test)]
mod vault_maintenance_tests {
    use super::*;
    use crate::{storage::Store, ssh::{SshCredential, SshTarget}};
    use zeroize::Zeroizing;

    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }
    fn fixture() -> (Fixture, PathBuf, CredentialInfo, CredentialInfo) {
        let dir = std::env::temp_dir().join(format!("winkterm-rotate-{}", uuid::Uuid::new_v4()));
        #[cfg(windows)]
        crate::vault_windows_acl::create_private_directory(&dir).unwrap();
        #[cfg(not(windows))]
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("vault.sqlite3");
        let a = CredentialInfo {
            id: "11111111-1111-4111-8111-111111111111".into(), owner_id: "alice".into(),
            label: "Password fixture".into(), host: "example.org".into(),
            port: 22, username: "remote".into(), auth_type: "password".into(),
        };
        let b = CredentialInfo {
            id: "22222222-2222-4222-8222-222222222222".into(), owner_id: "bob".into(),
            label: "PEM fixture".into(), auth_type: "key".into(), ..a.clone()
        };
        {
            let store = Store::open(&path).unwrap();
            store.enable_vault(VaultKey::from_bytes([11;32])).unwrap();
            store.save_ssh_credential(&a, &SshCredential::Password(
                Zeroizing::new("fixture password".into())
            )).unwrap();
            store.save_ssh_credential(&b, &SshCredential::PrivateKey {
                pem: Zeroizing::new("-----BEGIN OPENSSH PRIVATE KEY-----\nfixture\n-----END OPENSSH PRIVATE KEY-----".into()),
                passphrase: Some(Zeroizing::new("fixture passphrase".into())),
            }).unwrap();
        }
        (Fixture(dir), path, a, b)
    }

    fn insert_ai_fixture(db: &Connection, key: &VaultKey) -> crate::vault::AiKeyInfo {
        let info = crate::vault::AiKeyInfo {
            id: uuid::Uuid::new_v4().to_string(), provider:"anthropic".into(),
            model:"fixture".into(), base_url:"https://example.test/v1".into(),
        };
        let (nonce, ciphertext) = key.seal_ai_key(&info,"fixture-api-key").unwrap();
        db.execute("INSERT INTO ai_provider_keys(id,provider,model,base_url,nonce,ciphertext)
            VALUES (?1,?2,?3,?4,?5,?6)",
            params![info.id,info.provider,info.model,info.base_url,&nonce[..],ciphertext]).unwrap();
        info
    }

    #[test]
    fn mixed_vault_rotation_is_atomic_and_startup_validates_ai_keys() {
        let (_fixture,path,_,_) = fixture();
        let old = VaultKey::from_bytes([11;32]);
        let new = VaultKey::from_bytes([22;32]);
        {
            let mut db = Connection::open(&path).unwrap();
            let info = insert_ai_fixture(&db,&old);
            assert_eq!(validate_snapshot(&db,&old).unwrap(),3);
            db.execute_batch("CREATE TRIGGER inject_ai_failure BEFORE UPDATE ON ai_provider_keys
                BEGIN SELECT RAISE(ABORT,'injected failure'); END;").unwrap();
            assert!(rotate(&mut db,&old,&new).is_err());
            assert_eq!(verify_records(&db,&old).unwrap(),3);
            assert!(verify_records(&db,&new).is_err());
            db.execute_batch("DROP TRIGGER inject_ai_failure").unwrap();
            assert_eq!(rotate(&mut db,&old,&new).unwrap(),3);
            assert_eq!(validate_snapshot(&db,&new).unwrap(),3);
            let records = crate::vault::ai_key_records(&db).unwrap();
            assert_eq!(records[0].info,info);
            assert_eq!(new.open_ai_key(&info,&records[0].nonce,&records[0].ciphertext)
                .unwrap().as_str(),"fixture-api-key");
            assert!(verify_records(&db,&old).is_err());
        }
        {
            let store = Store::open(&path).unwrap();
            assert!(store.enable_vault(old).is_err());
            store.enable_vault(new).unwrap();
        }
        let db = Connection::open(&path).unwrap();
        db.execute("UPDATE ai_provider_keys SET base_url='https://tampered.test/v1'",[]).unwrap();
        assert!(validate_snapshot(&db,&VaultKey::from_bytes([22;32])).is_err());
        drop(db);
        assert!(Store::open(&path).unwrap().enable_vault(VaultKey::from_bytes([22;32])).is_err());
    }

    #[test]
    fn ai_only_vault_and_older_snapshot_verification() {
        let (_fixture,path,_,_) = fixture();
        let old = VaultKey::from_bytes([11;32]);
        let new = VaultKey::from_bytes([22;32]);
        let mut db = Connection::open(&path).unwrap();
        insert_ai_fixture(&db,&old);
        db.execute("DELETE FROM ssh_saved_credentials",[]).unwrap();
        assert_eq!(validate_snapshot(&db,&old).unwrap(),1);
        assert_eq!(rotate(&mut db,&old,&new).unwrap(),1);
        assert_eq!(validate_snapshot(&db,&new).unwrap(),1);
        // Older schema-version-1 databases did not have the AI table.
        db.execute_batch("DROP TABLE ai_provider_keys").unwrap();
        assert_eq!(crate::vault::verify_ai_keys(&db,&new).unwrap(),0);
        assert!(validate_snapshot(&db,&new).is_err());
    }

    #[test]
    fn rotation_preserves_owners_and_secrets_after_reopen() {
        let (_fixture, path, a, b) = fixture();
        let old = VaultKey::from_bytes([11;32]);
        let new = VaultKey::from_bytes([22;32]);
        {
            let mut db = Connection::open(&path).unwrap();
            assert_eq!(verify_records(&db, &old).unwrap(), 2);
            assert!(rotate(&mut db, &old, &old).is_err());
            assert!(rotate(&mut db, &new, &old).is_err());
            assert_eq!(rotate(&mut db, &old, &new).unwrap(), 2);
            assert!(verify_records(&db, &old).is_err());
            assert_eq!(verify_records(&db, &new).unwrap(), 2);
        }
        let store = Store::open(&path).unwrap();
        assert!(store.enable_vault(old).is_err());
        store.enable_vault(new).unwrap();
        let target = SshTarget { host: "example.org".into(), port: 22 };
        assert!(store.load_ssh_credential("bob", &a.id, &target, "remote").unwrap().is_none());
        match store.load_ssh_credential("alice", &a.id, &target, "remote").unwrap().unwrap() {
            SshCredential::Password(value) => assert_eq!(value.as_str(), "fixture password"),
            _ => panic!("Credential type changed"),
        }
        match store.load_ssh_credential("bob", &b.id, &target, "remote").unwrap().unwrap() {
            SshCredential::PrivateKey { pem, passphrase } => {
                assert!(pem.contains("fixture"));
                assert_eq!(passphrase.unwrap().as_str(), "fixture passphrase");
            }
            _ => panic!("Credential type changed"),
        }
    }

    #[test]
    fn failed_second_update_rolls_back_every_record() {
        let (_fixture, path, _, _) = fixture();
        let old = VaultKey::from_bytes([11;32]);
        let new = VaultKey::from_bytes([22;32]);
        let mut db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TRIGGER inject_failure BEFORE UPDATE ON ssh_saved_credentials
            WHEN OLD.owner_id='bob' BEGIN SELECT RAISE(ABORT,'injected failure'); END;").unwrap();
        let first = next_record(&db, None).unwrap().unwrap();
        assert!(rotate(&mut db, &old, &new).is_err());
        drop(db);
        let db = Connection::open(&path).unwrap();
        assert_eq!(verify_records(&db, &old).unwrap(), 2);
        assert!(verify_records(&db, &new).is_err());
        let after = next_record(&db, None).unwrap().unwrap();
        assert_eq!(first.nonce, after.nonce);
        assert_eq!(first.ciphertext, after.ciphertext);
        let audit: i64 = db.query_row("SELECT COUNT(*) FROM audit_log WHERE action='vault.rotate'", [], |row| row.get(0)).unwrap();
        assert_eq!(audit, 0);
    }

    #[test]
    fn corrupted_or_empty_vault_refuses_rotation() {
        let (_fixture, path, _, _) = fixture();
        let old = VaultKey::from_bytes([11;32]);
        let new = VaultKey::from_bytes([22;32]);
        let mut db = Connection::open(&path).unwrap();
        db.execute("UPDATE ssh_saved_credentials SET label='tampered' WHERE owner_id='bob'", []).unwrap();
        let first = next_record(&db, None).unwrap().unwrap();
        assert!(rotate(&mut db, &old, &new).is_err());
        assert_eq!(first.ciphertext, next_record(&db, None).unwrap().unwrap().ciphertext);
        db.execute("DELETE FROM ssh_saved_credentials", []).unwrap();
        assert!(rotate(&mut db, &old, &new).is_err());
    }

    #[test]
    fn process_lock_is_exclusive_and_released_on_drop() {
        let (_fixture, path, _, _) = fixture();
        let lock = DatabaseLock::acquire(&path).unwrap();
        assert!(DatabaseLock::acquire(&path).is_err());
        assert!(DatabaseLock::acquire(&path.parent().unwrap().join(".").join("vault.sqlite3")).is_err());
        // A duplicate open-file description must not delay intentional
        // release. This models a temporarily inherited descriptor on Unix.
        #[cfg(unix)]
        let inherited = lock._file.try_clone().unwrap();
        drop(lock);
        let reacquired = DatabaseLock::acquire(&path).expect("Released database lock must be immediately available");
        #[cfg(unix)]
        drop(inherited);
        assert!(DatabaseLock::acquire(&path).is_err());
        drop(reacquired);
        assert!(existing_database(&path.with_extension("missing")).is_err());
    }

    // The helper only exists in the unit-test executable. The parent
    // explicitly spawns this exact test with a disposable database.
    #[test]
    fn rotation_crash_child() {
        let Some(path) = std::env::var_os("WINKTERM_TEST_CRASH_DB") else { return; };
        let path = PathBuf::from(path);
        let marker = path.with_extension("crash-ready");
        let _lock = DatabaseLock::acquire(&path).unwrap();
        let mut db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA cache_size=1; PRAGMA cache_spill=ON;").unwrap();
        let old = VaultKey::from_bytes([11;32]);
        let new = VaultKey::from_bytes([22;32]);
        rotate_transaction(&mut db, &old, &new, |count| {
            if count == 1 {
                std::fs::write(&marker, b"first update complete")?;
                // The parent kills the process while the real transaction
                // is open. No unwinding or Transaction::drop can run.
                loop { std::thread::sleep(std::time::Duration::from_millis(100)); }
            }
            Ok(())
        }).unwrap();
    }

    #[test]
    fn forced_process_exit_recovers_uncommitted_rotation() {
        use std::{process::{Child, Command, Stdio}, time::{Duration, Instant}};
        struct KillOnDrop(Child);
        impl Drop for KillOnDrop {
            fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
        }
        let (_fixture, path, _, _) = fixture();
        let marker = path.with_extension("crash-ready");
        let before = {
            let db = Connection::open(&path).unwrap();
            let first = next_record(&db, None).unwrap().unwrap();
            let second = next_record(&db, Some(&first.info.id)).unwrap().unwrap();
            vec![(first.nonce, first.ciphertext), (second.nonce, second.ciphertext)]
        };
        let mut child = KillOnDrop(Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "vault_maintenance::vault_maintenance_tests::rotation_crash_child", "--nocapture"])
            .env("WINKTERM_TEST_CRASH_DB", &path)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
            .spawn().unwrap());
        let deadline = Instant::now() + Duration::from_secs(20);
        while !marker.exists() {
            assert!(child.0.try_wait().unwrap().is_none(), "Crash fixture exited before update");
            assert!(Instant::now() < deadline, "Crash fixture did not reach update");
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(DatabaseLock::acquire(&path).is_err());
        child.0.kill().unwrap();
        assert!(!child.0.wait().unwrap().success());
        let _lock = DatabaseLock::acquire(&path).unwrap();
        let mut db = Connection::open(&path).unwrap();
        let old = VaultKey::from_bytes([11;32]);
        let new = VaultKey::from_bytes([22;32]);
        assert_eq!(verify_records(&db, &old).unwrap(), 2);
        assert!(verify_records(&db, &new).is_err());
        let first = next_record(&db, None).unwrap().unwrap();
        let second = next_record(&db, Some(&first.info.id)).unwrap().unwrap();
        assert_eq!(before, vec![(first.nonce, first.ciphertext), (second.nonce, second.ciphertext)]);
        let audit: i64 = db.query_row("SELECT COUNT(*) FROM audit_log WHERE action='vault.rotate'", [], |row| row.get(0)).unwrap();
        assert_eq!(audit, 0);
        assert_eq!(rotate(&mut db, &old, &new).unwrap(), 2);
        assert_eq!(verify_records(&db, &new).unwrap(), 2);
    }

    #[test]
    fn memory_snapshot_includes_committed_wal_without_plaintext_stage() {
        let (_fixture, path, _, _) = fixture();
        let key = VaultKey::from_bytes([11;32]);
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
            INSERT INTO audit_log(action,outcome) VALUES ('memory.fixture','success');").unwrap();
        let (bytes, count) = memory_snapshot(&path, &key).unwrap();
        assert_eq!(count, 2);
        assert_eq!(validate_memory_snapshot(&bytes, &key).unwrap(), 2);
        assert!(validate_memory_snapshot(&bytes, &VaultKey::from_bytes([22;32])).is_err());
        let file = path.with_extension("snapshot");
        std::fs::write(&file, &bytes[..]).unwrap();
        let recovered = Connection::open_with_flags(&file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let audit: i64 = recovered.query_row("SELECT COUNT(*) FROM audit_log WHERE action='memory.fixture'", [], |r| r.get(0)).unwrap();
        assert_eq!(audit, 1);
        drop(recovered);
        drop(db);
        let mut malformed = bytes.to_vec();
        malformed[18] = 2;
        assert!(validate_memory_snapshot(&malformed, &key).is_err());
    }

    #[test]
    fn archive_crash_child() {
        let Some(path) = std::env::var_os("WINKTERM_TEST_ARCHIVE_CRASH_DB") else { return; };
        let path = PathBuf::from(path);
        let _lock = DatabaseLock::acquire(&path).unwrap();
        let output = path.with_extension("wkb");
        let marker = path.with_extension("archive-ready");
        archive_backup_observed(&path, &output, &VaultKey::from_bytes([11;32]),
            &VaultKey::from_bytes([22;32]), |archive| {
                // Publish the readiness marker only after its contents are complete.
                let temporary = marker.with_extension("marker-tmp");
                std::fs::write(&temporary, archive.to_str().context("Invalid fixture path")?)?;
                std::fs::rename(temporary, &marker)?;
                loop { std::thread::sleep(std::time::Duration::from_millis(100)); }
            }).unwrap();
    }

    #[test]
    fn interrupted_archive_leaves_no_published_partial_or_plaintext_stage() {
        use std::{process::{Child, Command, Stdio}, time::{Duration, Instant}};
        struct KillOnDrop(Child);
        impl Drop for KillOnDrop {
            fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
        }
        let (_fixture, path, _, _) = fixture();
        let marker = path.with_extension("archive-ready");
        let output = path.with_extension("wkb");
        let mut child = KillOnDrop(Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "vault_maintenance::vault_maintenance_tests::archive_crash_child", "--nocapture"])
            .env("WINKTERM_TEST_ARCHIVE_CRASH_DB", &path)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
        let deadline = Instant::now() + Duration::from_secs(30);
        while !marker.exists() {
            assert!(child.0.try_wait().unwrap().is_none(), "Archive fixture exited before publication");
            assert!(Instant::now() < deadline, "Archive fixture did not reach publication");
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(DatabaseLock::acquire(&path).is_err());
        assert!(DatabaseLock::acquire(&output).is_err());
        child.0.kill().unwrap();
        assert!(!child.0.wait().unwrap().success());
        assert!(!output.exists());
        let staged = PathBuf::from(std::fs::read_to_string(&marker).unwrap());
        let directory = staged.parent().unwrap();
        assert_eq!(std::fs::read_dir(directory).unwrap().count(), 1);
        assert_eq!(staged.file_name().unwrap(), "snapshot.wkb");
        #[cfg(windows)]
        {
            crate::vault_windows_acl::verify_private(directory, true).unwrap();
            crate::vault_windows_acl::verify_private(&staged, false).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(directory).unwrap().permissions().mode() & 0o077, 0);
            assert_eq!(std::fs::metadata(&staged).unwrap().permissions().mode() & 0o077, 0);
        }
        let key = VaultKey::from_bytes([11;32]);
        let backup_key = VaultKey::from_bytes([22;32]);
        let bytes = decrypt_archive(&staged, &backup_key).unwrap();
        assert_eq!(validate_memory_snapshot(&bytes, &key).unwrap(), 2);
        let _lock = DatabaseLock::acquire(&path).unwrap();
        assert_eq!(archive_backup(&path, &output, &key, &backup_key).unwrap(), 2);
        #[cfg(windows)]
        crate::vault_windows_acl::verify_private(&output, false).unwrap();
        assert_eq!(archive_restore(&output, None, &key, &backup_key).unwrap(), 2);
        // Only delete this test's orphan after the owning process is dead.
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn restore_crash_child() {
        let Some(source) = std::env::var_os("WINKTERM_TEST_RESTORE_CRASH_ARCHIVE") else { return; };
        let source = PathBuf::from(source);
        let _lock = DatabaseLock::acquire(&source).unwrap();
        let destination = source.with_extension("restored.sqlite3");
        let marker = source.with_extension("restore-ready");
        archive_restore_observed(&source, Some(&destination),
            &VaultKey::from_bytes([11;32]), &VaultKey::from_bytes([22;32]), |image| {
                let temporary = marker.with_extension("marker-tmp");
                std::fs::write(&temporary, image.to_str().context("Invalid fixture path")?)?;
                std::fs::rename(temporary, &marker)?;
                loop { std::thread::sleep(std::time::Duration::from_millis(100)); }
            }).unwrap();
    }

    #[test]
    fn interrupted_restore_keeps_archive_and_quarantines_staged_database() {
        use std::{process::{Child, Command, Stdio}, time::{Duration, Instant}};
        struct KillOnDrop(Child);
        impl Drop for KillOnDrop {
            fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
        }
        let (_fixture, path, _, _) = fixture();
        let key = VaultKey::from_bytes([11;32]);
        let backup_key = VaultKey::from_bytes([22;32]);
        let source = path.with_extension("wkb");
        {
            let _lock = DatabaseLock::acquire(&path).unwrap();
            assert_eq!(archive_backup(&path, &source, &key, &backup_key).unwrap(), 2);
        }
        let original = std::fs::read(&source).unwrap();
        let destination = source.with_extension("restored.sqlite3");
        let marker = source.with_extension("restore-ready");
        let mut child = KillOnDrop(Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "vault_maintenance::vault_maintenance_tests::restore_crash_child", "--nocapture"])
            .env("WINKTERM_TEST_RESTORE_CRASH_ARCHIVE", &source)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
        let deadline = Instant::now() + Duration::from_secs(30);
        while !marker.exists() {
            assert!(child.0.try_wait().unwrap().is_none(), "Restore fixture exited before publication");
            assert!(Instant::now() < deadline, "Restore fixture did not reach publication");
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(DatabaseLock::acquire(&source).is_err());
        assert!(DatabaseLock::acquire(&destination).is_err());
        child.0.kill().unwrap();
        assert!(!child.0.wait().unwrap().success());
        assert!(!destination.exists());
        assert_eq!(std::fs::read(&source).unwrap(), original);
        let staged = PathBuf::from(std::fs::read_to_string(&marker).unwrap());
        let directory = staged.parent().unwrap();
        #[cfg(windows)]
        {
            crate::vault_windows_acl::verify_private(directory, true).unwrap();
            crate::vault_windows_acl::verify_private(&staged, false).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(directory).unwrap().permissions().mode() & 0o077, 0);
            assert_eq!(std::fs::metadata(&staged).unwrap().permissions().mode() & 0o077, 0);
        }
        assert_eq!(standalone_snapshot(&staged, &key).unwrap(), 2);
        {
            let db = Connection::open_with_flags(&staged, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            let pending: i64 = db.query_row("SELECT pending FROM vault_recovery_state WHERE singleton=1",
                [], |r| r.get(0)).unwrap();
            assert_eq!(pending, 1);
        }
        let _lock = DatabaseLock::acquire(&source).unwrap();
        // Retry against a fresh output, then check the actual startup guard.
        assert_eq!(archive_restore(&source, Some(&destination), &key, &backup_key).unwrap(), 2);
        {
            let store = Store::open(&destination).unwrap();
            assert!(store.ensure_recovery_ready().is_err());
            store.enable_vault(VaultKey::from_bytes([11;32])).unwrap();
            assert_eq!(store.list_ssh_credentials("alice").unwrap().len(), 1);
            assert_eq!(store.list_ssh_credentials("bob").unwrap().len(), 1);
        }
        assert_eq!(std::fs::read(&source).unwrap(), original);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn restore_publication_collision_preserves_existing_destination() {
        let (_fixture, path, _, _) = fixture();
        let key = VaultKey::from_bytes([11;32]);
        let backup_key = VaultKey::from_bytes([22;32]);
        let source = path.with_extension("wkb");
        let destination = path.with_extension("restored.sqlite3");
        {
            let _lock = DatabaseLock::acquire(&path).unwrap();
            archive_backup(&path, &source, &key, &backup_key).unwrap();
        }
        let _lock = DatabaseLock::acquire(&source).unwrap();
        let original = std::fs::read(&source).unwrap();
        let result = archive_restore_observed(&source, Some(&destination), &key, &backup_key, |_| {
            // Emulate a noncooperating writer creating the destination after
            // preflight. The real publication must still refuse overwrite.
            std::fs::write(&destination, b"existing fixture")?;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read(&destination).unwrap(), b"existing fixture");
        assert_eq!(std::fs::read(&source).unwrap(), original);
        assert!(!std::fs::read_dir(path.parent().unwrap()).unwrap().any(|entry|
            entry.unwrap().file_name().to_string_lossy().starts_with(".winkterm-snapshot-")));
    }
}
