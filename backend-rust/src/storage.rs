use anyhow::{bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use crate::ssh::{HostTrust, ObservedHostKey, PinResult};
use crate::config::{Config, RbacAccount, Role};
use crate::auth::ApiLease;
use crate::ssh::{SshCredential, SshTarget};
use crate::vault::{CredentialInfo, VaultKey};
use std::sync::Arc;
use std::{path::Path, sync::Mutex};

// SQLite INTEGER is signed. rusqlite 0.41 no longer implements
// FromSql for u64; preserve checked conversion instead of wrapping.
pub(crate) fn nonnegative_integer(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(index)?;
    u64::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, value))
}

/// AI providers are configured independently per task.
/// This stores routing policy only; it does not run model inference yet.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelRoute {
    pub mode: String,
    pub provider: String,
    pub model: String,
    pub approval: String,
}

impl ModelRoute {
    pub fn validate(&self) -> Result<()> {
        if !matches!(
            self.mode.as_str(),
            "chat" | "craft" | "ask" | "terminal" | "reviewer"
        ) {
            bail!("Unsupported AI task mode");
        }
        if !matches!(
            self.provider.as_str(),
            "openai" | "anthropic" | "ollama" | "codex" | "custom"
        ) {
            bail!("Unsupported provider");
        }
        if self.model.trim().is_empty() || self.model.len() > 160
            || self.model.trim() != self.model || self.model.chars().any(char::is_control) {
            bail!("Invalid model name");
        }
        if !matches!(self.approval.as_str(), "deny" | "ask" | "read_only") {
            bail!("Unknown approval policy; automatic execution is disabled in Alpha");
        }
        Ok(())
    }
}

/// Only non-secret transfer checkpoints are durable. SSH passwords,
/// private keys and passphrases must never appear in this structure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadCheckpoint {
    pub id: String,
    pub owner_id: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub relative_path: String,
    pub remote_stage_name: String,
    pub total_bytes: u64,
    pub expected_sha256: String,
    pub offset: u64,
    pub created_at_secs: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiTokenOverride {
    pub user_id: String,
    pub token_hash: Option<[u8; 32]>,
    pub revoked: bool,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct AccountStatus {
    pub user_id: String,
    pub role: &'static str,
    pub revoked: bool,
    pub rotated: bool,
}

// An activated recovery marker disables config-only token fallback forever
// for this database. Missing marker is the ordinary pre-recovery policy;
// malformed or pending markers fail closed.
fn recovery_mode(db: &Connection) -> Result<bool> {
    let marker: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='vault_recovery_state')",
        [], |row| row.get(0),
    )?;
    if !marker { return Ok(false); }
    let state: (i64, Option<i64>) = db.query_row(
        "SELECT COUNT(*), MIN(CASE WHEN singleton=1 THEN pending ELSE -1 END) FROM vault_recovery_state",
        [], |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if state != (1, Some(0)) {
        bail!("Restored database is quarantined; complete offline vault recovery activation");
    }
    Ok(true)
}

pub(crate) fn effective_api_token<'a>(account: &'a RbacAccount,
    override_state: Option<&'a ApiTokenOverride>, recovered: bool) -> Option<&'a [u8; 32]> {
    if override_state.is_some_and(|r| r.revoked) { return None; }
    let stored = override_state.and_then(|r| r.token_hash.as_ref());
    if recovered { stored } else { stored.or(Some(&account.token_hash)) }
}

#[derive(Debug)]
pub(crate) struct StaleAdminAuthorization;

impl std::fmt::Display for StaleAdminAuthorization {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Administrator authorization expired")
    }
}
impl std::error::Error for StaleAdminAuthorization {}

#[derive(Debug)]
pub(crate) struct StaleStorageAuthorization;
impl std::fmt::Display for StaleStorageAuthorization {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Storage authorization expired")
    }
}
impl std::error::Error for StaleStorageAuthorization {}

pub struct Store {
    db: Mutex<Connection>,
    vault: Mutex<Option<Arc<VaultKey>>>,
    // Independent from the SSH/SFTP work budget: blocking operations can
    // themselves perform synchronous live authorization.
    pub(crate) auth_slots: Arc<tokio::sync::Semaphore>,
    pub(crate) web_sessions: crate::web_session::Registry,
    pub(crate) storage_slots: Arc<tokio::sync::Semaphore>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        Self::init(db)
    }

    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(db: Connection) -> Result<Self> {
        // Bound SQLite's own wait for another connection's file lock.
        // This is not a deadline for SQL execution or the Rust mutex.
        db.busy_timeout(std::time::Duration::from_secs(2))?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS schema_meta (
               version INTEGER NOT NULL
             );
             INSERT INTO schema_meta (version)
               SELECT 1 WHERE NOT EXISTS (SELECT 1 FROM schema_meta);
             CREATE TABLE IF NOT EXISTS ai_routes (
               mode TEXT PRIMARY KEY,
               provider TEXT NOT NULL,
               model TEXT NOT NULL,
               approval TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS ai_managed_profiles (
               singleton INTEGER PRIMARY KEY CHECK(singleton=1),
               revision INTEGER NOT NULL CHECK(revision > 0),
               profiles_json TEXT NOT NULL CHECK(length(CAST(profiles_json AS BLOB)) <= 32768)
             );
             CREATE TABLE IF NOT EXISTS ai_chat_history (
               owner_id TEXT NOT NULL,
               conversation_id TEXT NOT NULL,
               revision TEXT NOT NULL,
               title TEXT NOT NULL DEFAULT '',
               updated_at INTEGER NOT NULL DEFAULT 0,
               turns_json TEXT NOT NULL CHECK(length(CAST(turns_json AS BLOB)) <= 800000),
               PRIMARY KEY(owner_id, conversation_id)
             );
             CREATE TABLE IF NOT EXISTS ssh_host_keys (
               host TEXT NOT NULL,
               port INTEGER NOT NULL CHECK(port BETWEEN 1 AND 65535),
               algorithm TEXT NOT NULL,
               public_key BLOB NOT NULL,
               fingerprint_sha256 TEXT NOT NULL,
               confirmed_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
               PRIMARY KEY(host, port)
             );
             CREATE TABLE IF NOT EXISTS sftp_upload_checkpoints (
               id TEXT PRIMARY KEY NOT NULL,
               owner_id TEXT NOT NULL DEFAULT 'legacy-admin',
               host TEXT NOT NULL,
               port INTEGER NOT NULL CHECK(port BETWEEN 1 AND 65535),
               username TEXT NOT NULL,
               relative_path TEXT NOT NULL,
               remote_stage_name TEXT NOT NULL,
               total_bytes INTEGER NOT NULL CHECK(total_bytes BETWEEN 1 AND 33554432),
               expected_sha256 TEXT NOT NULL,
               offset INTEGER NOT NULL CHECK(offset >= 0 AND offset <= total_bytes),
               created_at_secs INTEGER NOT NULL CHECK(created_at_secs > 0),
               terminal_intent INTEGER NOT NULL DEFAULT 0 CHECK(terminal_intent IN (0,1))
             );
             CREATE TABLE IF NOT EXISTS ssh_saved_credentials (
               id TEXT PRIMARY KEY NOT NULL,
               owner_id TEXT NOT NULL,
               label TEXT NOT NULL,
               host TEXT NOT NULL,
               port INTEGER NOT NULL CHECK(port BETWEEN 1 AND 65535),
               username TEXT NOT NULL,
               auth_type TEXT NOT NULL CHECK(auth_type IN ('password','key')),
               nonce BLOB NOT NULL CHECK(length(nonce) = 12),
               ciphertext BLOB NOT NULL CHECK(length(ciphertext) BETWEEN 17 AND 81920)
             );
             CREATE INDEX IF NOT EXISTS idx_ssh_credentials_owner
               ON ssh_saved_credentials(owner_id, label, id);
             CREATE TABLE IF NOT EXISTS ai_provider_keys (
               id TEXT PRIMARY KEY NOT NULL,
               provider TEXT NOT NULL CHECK(provider IN ('openai','ollama','anthropic')),
               model TEXT NOT NULL CHECK(length(CAST(model AS BLOB)) BETWEEN 1 AND 160),
               base_url TEXT NOT NULL CHECK(length(CAST(base_url AS BLOB)) BETWEEN 1 AND 2048),
               nonce BLOB NOT NULL CHECK(length(nonce)=12),
               ciphertext BLOB NOT NULL CHECK(length(ciphertext) BETWEEN 17 AND 4112),
               UNIQUE(provider,model,base_url)
             );
             CREATE TABLE IF NOT EXISTS api_token_overrides (
               user_id TEXT PRIMARY KEY NOT NULL,
               token_sha256 BLOB,
               revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN (0, 1)),
               CHECK(token_sha256 IS NULL OR length(token_sha256) = 32)
             );
             CREATE TABLE IF NOT EXISTS audit_log (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
               action TEXT NOT NULL,
               outcome TEXT NOT NULL
             );",
        )?;
        // In-place migration of Alpha databases created before multi-user
        // RBAC. Old rows are quarantined under a reserved owner identity
        // that is not provisionable as an ordinary RBAC user.
        let owner_exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('sftp_upload_checkpoints') WHERE name='owner_id')",
            [], |row| row.get(0),
        )?;
        if !owner_exists {
            db.execute_batch(
                "ALTER TABLE sftp_upload_checkpoints
                 ADD COLUMN owner_id TEXT NOT NULL DEFAULT 'legacy-admin';"
            )?;
        }
        let terminal_exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('sftp_upload_checkpoints') WHERE name='terminal_intent')",
            [], |row| row.get(0),
        )?;
        if !terminal_exists {
            db.execute_batch(
                "ALTER TABLE sftp_upload_checkpoints
                 ADD COLUMN terminal_intent INTEGER NOT NULL DEFAULT 0 CHECK(terminal_intent IN (0,1));"
            )?;
        }
        // Additive migration for databases from the initial chat-history alpha.
        for (column, sql) in [
            ("title", "ALTER TABLE ai_chat_history ADD COLUMN title TEXT NOT NULL DEFAULT ''"),
            ("updated_at", "ALTER TABLE ai_chat_history ADD COLUMN updated_at INTEGER NOT NULL DEFAULT 0"),
        ] {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('ai_chat_history') WHERE name=?1)",
                [column], |row| row.get(0),
            )?;
            if !exists { db.execute_batch(sql)?; }
        }
        Ok(Self { db: Mutex::new(db), vault: Mutex::new(None),
            auth_slots: Arc::new(tokio::sync::Semaphore::new(64)),
            web_sessions: crate::web_session::Registry::default(),
            storage_slots: Arc::new(tokio::sync::Semaphore::new(8)) })
    }

    /// Restored databases cannot serve until the offline recovery ceremony
    /// explicitly resets stale authorization and remote trust. Legacy live
    /// databases without a recovery marker keep their existing behavior.
    pub fn ensure_recovery_ready(&self) -> Result<()> {
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        recovery_mode(&db)?;
        Ok(())
    }

    /// Before listening, require the vault key and an explicitly active
    /// persisted admin for a recovered database. No legacy-mode downgrade.
    pub fn ensure_recovery_authorization(&self, cfg: &Config) -> Result<()> {
        let (recovered, overrides) = self.api_auth_state()?;
        if !recovered { return Ok(()); }
        let accounts = cfg.rbac_accounts.as_ref()
            .ok_or_else(|| anyhow::anyhow!("Recovered database requires RBAC"))?;
        if !cfg.access_key.is_empty() {
            bail!("Recovered database forbids a legacy global key");
        }
        if !self.vault_enabled() {
            bail!("Recovered database requires the vault master key");
        }
        if !accounts.iter().any(|account| account.role == Role::Admin
            && effective_api_token(account,
                overrides.iter().find(|r| r.user_id == account.id), true).is_some()) {
            bail!("Recovered database requires an explicitly activated administrator");
        }
        Ok(())
    }

    /// Called once by the server bootstrap, before accepting requests.
    /// An absent master key leaves saved-credential operations disabled.
    pub fn enable_vault(&self, key: VaultKey) -> Result<()> {
        let mut lock = self.vault.lock()
            .map_err(|_| anyhow::anyhow!("Vault key lock poisoned"))?;
        if lock.is_some() { bail!("SSH vault key is already configured"); }
        // Refuse a wrong key or tampered existing record before accepting
        // requests; do not create a vault containing mixed master keys.
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let mut stmt = db.prepare(
            "SELECT id,owner_id,label,host,port,username,auth_type,nonce,ciphertext
             FROM ssh_saved_credentials"
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let info = CredentialInfo {
                id: row.get(0)?, owner_id: row.get(1)?, label: row.get(2)?,
                host: row.get(3)?, port: row.get(4)?, username: row.get(5)?,
                auth_type: row.get(6)?,
            };
            let nonce: Vec<u8> = row.get(7)?;
            let ciphertext: Vec<u8> = row.get(8)?;
            key.open(&info, &nonce, &ciphertext)
                .map_err(|_| anyhow::anyhow!("SSH vault startup validation failed; check the original master key and database integrity"))?;
        }
        crate::vault::verify_ai_keys(&db, &key)?;
        *lock = Some(Arc::new(key));
        Ok(())
    }

    pub fn vault_enabled(&self) -> bool {
        self.vault.lock().is_ok_and(|key| key.is_some())
    }

    fn require_vault(&self) -> Result<Arc<VaultKey>> {
        self.vault.lock()
            .map_err(|_| anyhow::anyhow!("Vault key lock poisoned"))?
            .as_ref().cloned()
            .ok_or_else(|| anyhow::anyhow!("SSH vault is disabled; configure an explicit master key source"))
    }

    pub(crate) fn save_ai_key_checked(&self, info: &crate::vault::AiKeyInfo, secret: &str, lease: &ApiLease) -> Result<()> {
        let key = self.require_vault()?;
        let (nonce,ciphertext) = key.seal_ai_key(info,secret)?;
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_storage_lease(&tx, Some(lease), true)?;
        let records = crate::vault::ai_key_records(&tx)?;
        if let Some(existing) = records.iter().find(|record| record.info.id == info.id) {
            if &existing.info != info { bail!("AI credential metadata conflict"); }
            key.open_ai_key(&existing.info,&existing.nonce,&existing.ciphertext)?;
            tx.execute("UPDATE ai_provider_keys SET nonce=?1,ciphertext=?2 WHERE id=?3",
                params![&nonce[..],ciphertext,info.id])?;
        } else {
            if records.len() >= 16 { bail!("AI credential capacity reached"); }
            tx.execute("INSERT INTO ai_provider_keys(id,provider,model,base_url,nonce,ciphertext)
                VALUES (?1,?2,?3,?4,?5,?6)",
                params![info.id,info.provider,info.model,info.base_url,&nonce[..],ciphertext])?;
        }
        tx.execute("INSERT INTO audit_log(action,outcome) VALUES ('ai.key.save','success')",[])?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn load_ai_key_checked(&self, info: &crate::vault::AiKeyInfo, lease: &ApiLease)
        -> Result<Option<zeroize::Zeroizing<String>>>
    {
        let key = self.require_vault()?;
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)?;
        Self::check_storage_lease(&tx, Some(lease), true)?;
        let records = crate::vault::ai_key_records(&tx)?;
        let result = match records.iter().find(|record| record.info.id == info.id) {
            None => None,
            Some(record) => {
                if &record.info != info { bail!("AI credential metadata conflict"); }
                Some(key.open_ai_key(info,&record.nonce,&record.ciphertext)?)
            }
        };
        tx.commit()?;
        Ok(result)
    }

    pub(crate) fn list_ai_key_info_checked(&self, lease: &ApiLease) -> Result<Vec<crate::vault::AiKeyInfo>> {
        self.require_vault()?;
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)?;
        Self::check_storage_lease(&tx,Some(lease),true)?;
        let result = crate::vault::ai_key_records(&tx)?.into_iter().map(|record| record.info).collect();
        tx.commit()?;
        Ok(result)
    }

    pub(crate) fn delete_ai_key_checked(&self, id: &str, lease: &ApiLease) -> Result<()> {
        self.require_vault()?;
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_storage_lease(&tx,Some(lease),true)?;
        tx.execute("DELETE FROM ai_provider_keys WHERE id=?1",[id])?;
        tx.execute("INSERT INTO audit_log(action,outcome) VALUES ('ai.key.delete','success')",[])?;
        tx.commit()?;
        Ok(())
    }

    /// Credential payload is authenticated against all metadata, including
    /// owner and remote SSH target. Never return the plaintext from HTTP.
    pub fn save_ssh_credential(
        &self, info: &CredentialInfo, secret: &SshCredential,
    ) -> Result<()> {
        self.save_credential_inner(info, secret, None)
    }

    pub(crate) fn save_ssh_credential_checked(
        &self, info: &CredentialInfo, secret: &SshCredential, lease: &ApiLease,
    ) -> Result<()> {
        self.save_credential_inner(info, secret, Some(lease))
    }

    fn save_credential_inner(
        &self, info: &CredentialInfo, secret: &SshCredential, lease: Option<&ApiLease>,
    ) -> Result<()> {
        let key = self.require_vault()?;
        let (nonce, ciphertext) = key.seal(info, secret)?;
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_storage_lease(&tx, lease, true)?;
        let count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM ssh_saved_credentials WHERE owner_id=?1",
            [&info.owner_id], |row| row.get(0),
        )?;
        if count >= 12 { bail!("Too many saved SSH credentials for this user"); }
        tx.execute(
            "INSERT INTO ssh_saved_credentials
                (id,owner_id,label,host,port,username,auth_type,nonce,ciphertext)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                info.id, info.owner_id, info.label, info.host,
                info.port, info.username, info.auth_type,
                &nonce[..], ciphertext
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_ssh_credentials(&self, owner_id: &str) -> Result<Vec<CredentialInfo>> {
        self.require_vault()?;
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let mut stmt = db.prepare(
            "SELECT id,owner_id,label,host,port,username,auth_type
             FROM ssh_saved_credentials WHERE owner_id=?1
             ORDER BY label,id"
        )?;
        let rows = stmt.query_map([owner_id], |row| Ok(CredentialInfo {
            id: row.get(0)?, owner_id: row.get(1)?,
            label: row.get(2)?, host: row.get(3)?,
            port: row.get(4)?, username: row.get(5)?,
            auth_type: row.get(6)?,
        }))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Only the owner may decrypt, including when an administrator knows
    /// another user's UUID. SSH target/username must match exactly, and
    /// AES-GCM authenticates all stored metadata against row substitution.
    pub fn load_ssh_credential(
        &self, owner_id: &str, id: &str, target: &SshTarget,
        username: &str,
    ) -> Result<Option<SshCredential>> {
        if uuid::Uuid::parse_str(id).is_err() { return Ok(None); }
        let key = self.require_vault()?;
        let item = {
            let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
            db.query_row(
                "SELECT id,owner_id,label,host,port,username,auth_type,nonce,ciphertext
                 FROM ssh_saved_credentials WHERE id=?1 AND owner_id=?2",
                params![id, owner_id],
                |row| {
                    let info = CredentialInfo {
                        id: row.get(0)?, owner_id: row.get(1)?,
                        label: row.get(2)?, host: row.get(3)?,
                        port: row.get(4)?, username: row.get(5)?,
                        auth_type: row.get(6)?,
                    };
                    let nonce: Vec<u8> = row.get(7)?;
                    let ciphertext: Vec<u8> = row.get(8)?;
                    Ok((info,nonce,ciphertext))
                },
            ).optional()?
        };
        let Some((info,nonce,ciphertext)) = item else { return Ok(None); };
        if !info.matches_target(&target.canonical_host(), target.port, username) {
            return Ok(None);
        }
        Ok(Some(key.open(&info, &nonce, &ciphertext)?))
    }

    /// Rename only the label. It is part of the authenticated envelope,
    /// so verify and reseal under the same transaction with a fresh nonce.
    /// The owner comes exclusively from the current authorization lease.
    pub(crate) fn rename_ssh_credential_checked(
        &self, id: &str, expected_label: &str, label: &str, lease: &ApiLease,
    ) -> Result<Option<CredentialInfo>> {
        if uuid::Uuid::parse_str(id).is_err() { return Ok(None); }
        let key = self.require_vault()?;
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_storage_lease(&tx, Some(lease), true)?;
        let item = tx.query_row(
            "SELECT id,owner_id,label,host,port,username,auth_type,nonce,ciphertext
             FROM ssh_saved_credentials WHERE id=?1 AND owner_id=?2",
            params![id, lease.owner_id()],
            |row| Ok((CredentialInfo {
                id: row.get(0)?, owner_id: row.get(1)?, label: row.get(2)?,
                host: row.get(3)?, port: row.get(4)?, username: row.get(5)?,
                auth_type: row.get(6)?,
            }, row.get::<_, Vec<u8>>(7)?, row.get::<_, Vec<u8>>(8)?)),
        ).optional()?;
        let Some((mut info, nonce, ciphertext)) = item else { return Ok(None); };
        if info.label != expected_label { bail!("Saved SSH credential label conflict"); }
        let secret = key.open(&info, &nonce, &ciphertext)?;
        if info.label != label {
            info.label = label.to_owned();
            info.validate()?;
            let (new_nonce, new_ciphertext) = key.seal(&info, &secret)?;
            let changed = tx.execute(
                "UPDATE ssh_saved_credentials SET label=?1,nonce=?2,ciphertext=?3
                 WHERE id=?4 AND owner_id=?5 AND label=?6",
                params![info.label, &new_nonce[..], new_ciphertext, id, lease.owner_id(), expected_label],
            )?;
            if changed != 1 { bail!("Saved SSH credential label conflict"); }
        }
        drop(secret);
        tx.commit()?;
        Ok(Some(info))
    }

    /// Replace the entire record, never reuse the old secret. A fresh UUID
    /// invalidates old saved references (including VNC snapshots/tickets).
    /// Delete+insert is atomic and works at the per-owner capacity limit.
    pub(crate) fn replace_ssh_credential_checked(
        &self, id: &str, expected_label: &str, replacement: &CredentialInfo,
        secret: &SshCredential, fingerprint: &str, lease: &ApiLease,
    ) -> Result<Option<CredentialInfo>> {
        if uuid::Uuid::parse_str(id).is_err() { return Ok(None); }
        if replacement.owner_id != lease.owner_id() || replacement.id == id {
            bail!("Invalid replacement scope");
        }
        let key = self.require_vault()?;
        let (new_nonce, new_ciphertext) = key.seal(replacement, secret)?;
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_storage_lease(&tx, Some(lease), true)?;
        let item = tx.query_row(
            "SELECT id,owner_id,label,host,port,username,auth_type,nonce,ciphertext
             FROM ssh_saved_credentials WHERE id=?1 AND owner_id=?2",
            params![id, lease.owner_id()],
            |row| Ok((CredentialInfo {
                id: row.get(0)?, owner_id: row.get(1)?, label: row.get(2)?,
                host: row.get(3)?, port: row.get(4)?, username: row.get(5)?,
                auth_type: row.get(6)?,
            }, row.get::<_,Vec<u8>>(7)?, row.get::<_,Vec<u8>>(8)?)),
        ).optional()?;
        let Some((old,nonce,ciphertext)) = item else { return Ok(None); };
        if old.label != expected_label { bail!("Saved SSH credential label conflict"); }
        // Verify the old authenticated envelope, but never transfer its secret.
        drop(key.open(&old, &nonce, &ciphertext)?);
        let pinned: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM ssh_host_keys WHERE host=?1 AND port=?2 AND fingerprint_sha256=?3)",
            params![replacement.host,replacement.port,fingerprint], |row| row.get(0),
        )?;
        if !pinned { bail!("Replacement target is not pinned"); }
        if tx.execute("DELETE FROM ssh_saved_credentials WHERE id=?1 AND owner_id=?2",
            params![id,lease.owner_id()])? != 1 { bail!("Replacement source disappeared"); }
        tx.execute(
            "INSERT INTO ssh_saved_credentials (id,owner_id,label,host,port,username,auth_type,nonce,ciphertext)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![replacement.id,replacement.owner_id,replacement.label,replacement.host,
                replacement.port,replacement.username,replacement.auth_type,&new_nonce[..],new_ciphertext],
        )?;
        tx.commit()?;
        Ok(Some(replacement.clone()))
    }

    /// Deleting a foreign credential is indistinguishable from a missing
    /// identifier, and it never returns the underlying credential secret.
    pub fn delete_ssh_credential(&self, owner_id: &str, id: &str) -> Result<bool> {
        self.delete_credential_inner(owner_id, id, None)
    }

    pub(crate) fn delete_ssh_credential_checked(
        &self, owner_id: &str, id: &str, lease: &ApiLease,
    ) -> Result<bool> {
        self.delete_credential_inner(owner_id, id, Some(lease))
    }

    fn delete_credential_inner(&self, owner_id: &str, id: &str, lease: Option<&ApiLease>) -> Result<bool> {
        self.require_vault()?;
        if uuid::Uuid::parse_str(id).is_err() { return Ok(false); }
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_storage_lease(&tx, lease, true)?;
        let deleted = tx.execute(
            "DELETE FROM ssh_saved_credentials WHERE id=?1 AND owner_id=?2",
            params![id, owner_id],
        )? == 1;
        tx.commit()?;
        Ok(deleted)
    }

    fn check_storage_lease(db: &Connection, lease: Option<&ApiLease>, has_vault: bool) -> Result<()> {
        if let Some(lease) = lease {
            let recovered = recovery_mode(db)?;
            let overrides = Self::read_api_token_overrides(db)?;
            if !lease.matches_snapshot(&overrides, recovered, has_vault) {
                return Err(StaleStorageAuthorization.into());
            }
        }
        Ok(())
    }

    /// Retrieve only digests and flags, never plaintext tokens. A database
    /// failure causes callers to fail closed.
    pub fn list_api_token_overrides(&self) -> Result<Vec<ApiTokenOverride>> {
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        Self::read_api_token_overrides(&db)
    }

    pub(crate) fn api_auth_state(&self) -> Result<(bool, Vec<ApiTokenOverride>)> {
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        Ok((recovery_mode(&db)?, Self::read_api_token_overrides(&db)?))
    }

    fn read_api_token_overrides(db: &Connection) -> Result<Vec<ApiTokenOverride>> {
        let mut stmt = db.prepare(
            "SELECT user_id, token_sha256, revoked FROM api_token_overrides ORDER BY user_id"
        )?;
        let rows = stmt.query_map([], |row| {
            let digest: Option<Vec<u8>> = row.get(1)?;
            let digest = digest.map(|bytes| {
                <[u8; 32]>::try_from(bytes).map_err(|_| rusqlite::Error::InvalidQuery)
            }).transpose()?;
            Ok(ApiTokenOverride {
                user_id: row.get(0)?,
                token_hash: digest,
                revoked: row.get::<_, i64>(2)? != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn list_api_accounts(&self, cfg: &Config) -> Result<Vec<AccountStatus>> {
        let accounts = cfg.rbac_accounts.as_ref()
            .ok_or_else(|| anyhow::anyhow!("Multiuser token management is not enabled"))?;
        let (recovered, overrides) = self.api_auth_state()?;
        Ok(accounts.iter().map(|account| {
            let override_state = overrides.iter().find(|r| r.user_id == account.id);
            AccountStatus {
                user_id: account.id.clone(),
                role: account.role.as_str(),
                revoked: effective_api_token(account, override_state, recovered).is_none(),
                rotated: override_state.is_some_and(|r| r.token_hash.is_some()),
            }
        }).collect())
    }

    /// Trusted in-process maintenance helper. HTTP handlers must use the
    /// checked variants below, never this unauthenticated storage method.
    pub fn rotate_api_token(
        &self, cfg: &Config, user_id: &str, digest: [u8; 32],
    ) -> Result<()> {
        self.mutate_api_token(cfg, user_id, Some(digest), None).map(|_| ())
    }

    /// Trusted in-process maintenance helper, not an authorization boundary.
    pub fn revoke_api_token(&self, cfg: &Config, user_id: &str) -> Result<()> {
        self.mutate_api_token(cfg, user_id, None, None).map(|_| ())
    }

    pub(crate) fn rotate_api_token_checked(
        &self, cfg: &Config, actor: &str, original: &[u8; 32],
        user_id: &str, digest: [u8; 32],
    ) -> Result<Option<[u8; 32]>> {
        self.mutate_api_token(cfg, user_id, Some(digest), Some((actor, original)))
    }

    pub(crate) fn revoke_api_token_checked(
        &self, cfg: &Config, actor: &str, original: &[u8; 32], user_id: &str,
    ) -> Result<Option<[u8; 32]>> {
        self.mutate_api_token(cfg, user_id, None, Some((actor, original)))
    }

    fn mutate_api_token(
        &self, cfg: &Config, user_id: &str, replacement: Option<[u8; 32]>,
        actor: Option<(&str, &[u8; 32])>,
    ) -> Result<Option<[u8; 32]>> {
        let accounts = cfg.rbac_accounts.as_ref()
            .ok_or_else(|| anyhow::anyhow!("Multiuser token management disabled"))?;
        // Never acquire the vault lock while holding the database lock.
        let has_vault = self.vault_enabled();
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let recovered = recovery_mode(&tx)?;
        let overrides = Self::read_api_token_overrides(&tx)?;
        if let Some((owner, digest)) = actor {
            if (recovered && (!has_vault || !cfg.access_key.is_empty()))
                || !crate::auth::rbac_principal_for_digest(&self.web_sessions.origin_digest(digest), cfg, &overrides, recovered)
                    .is_some_and(|p| p.id == owner && p.role == Role::Admin)
            {
                return Err(StaleAdminAuthorization.into());
            }
        }
        let current = accounts.iter().find(|a| a.id == user_id)
            .ok_or_else(|| anyhow::anyhow!("Unknown API account"))?;

        // Capture the displaced generation within the same transaction.
        let displaced = effective_api_token(current,
            overrides.iter().find(|r| r.user_id == user_id), recovered).copied();
        if let Some(digest) = replacement {
            // No intentional token reuse, including currently retained
            // revoked hashes and configured fallback tokens. A random
            // collision must not alias another account or revive a key.
            if accounts.iter().any(|a| bool::from(a.token_hash.ct_eq(&digest)))
                || overrides.iter().any(|r| r.token_hash.as_ref()
                    .is_some_and(|hash| bool::from(hash.ct_eq(&digest))))
            {
                bail!("API token digest already exists");
            }
            tx.execute(
                "INSERT INTO api_token_overrides(user_id,token_sha256,revoked)
                 VALUES (?1,?2,0)
                 ON CONFLICT(user_id) DO UPDATE SET token_sha256=excluded.token_sha256, revoked=0",
                params![user_id, &digest[..]],
            )?;
        } else {
            if current.role == Role::Admin {
                let remaining = accounts.iter().filter(|a| a.role == Role::Admin && a.id != user_id)
                    .any(|account| effective_api_token(account,
                        overrides.iter().find(|r| r.user_id == account.id), recovered)
                        .is_some_and(|digest| crate::auth::rbac_principal_for_digest(
                            digest, cfg, &overrides, recovered).is_some_and(|p| p.id == account.id)));
                if !remaining {
                    bail!("Cannot revoke the final active administrator");
                }
            }
            tx.execute(
                "INSERT INTO api_token_overrides(user_id,token_sha256,revoked)
                 VALUES (?1,NULL,1)
                 ON CONFLICT(user_id) DO UPDATE SET revoked=1",
                [user_id],
            )?;
        }
        tx.commit()?;
        Ok(displaced)
    }

    pub fn save_upload_checkpoint(&self, state: &UploadCheckpoint) -> Result<()> {
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        db.execute(
            "INSERT INTO sftp_upload_checkpoints(
                id,owner_id,host,port,username,relative_path,remote_stage_name,
                total_bytes,expected_sha256,offset,created_at_secs
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                state.id, state.owner_id, state.host, state.port, state.username,
                state.relative_path, state.remote_stage_name,
                i64::try_from(state.total_bytes)?, state.expected_sha256,
                i64::try_from(state.offset)?, i64::try_from(state.created_at_secs)?,
            ],
        )?;
        Ok(())
    }

    /// Compare-and-set avoids acknowledging a remote chunk unless its
    /// verified length can also be made durable in SQLite.
    pub fn advance_upload_checkpoint(&self, id: &str, old: u64, new: u64) -> Result<()> {
        if new <= old || new > 32 * 1024 * 1024 {
            bail!("Invalid persisted upload offset advancement");
        }
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let updated = db.execute(
            "UPDATE sftp_upload_checkpoints SET offset=?1
             WHERE id=?2 AND offset=?3 AND total_bytes>=?1 AND terminal_intent=0",
            params![new as i64, id, old as i64],
        )?;
        if updated != 1 {
            bail!("Upload checkpoint was changed or removed");
        }
        Ok(())
    }

    /// Persist a terminal intent before a remote rename/unlink. SQLite
    /// cannot participate in the SFTP transaction: after this commits,
    /// a crash or ambiguous network error must never retry remote mutation.
    pub(crate) fn mark_upload_terminal(&self, id: &str) -> Result<()> {
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let updated = db.execute(
            "UPDATE sftp_upload_checkpoints SET terminal_intent=1 WHERE id=?1 AND terminal_intent=0",
            [id],
        )?;
        if updated != 1 { bail!("Upload checkpoint is missing or already terminal"); }
        Ok(())
    }

    pub fn remove_upload_checkpoint(&self, id: &str) -> Result<()> {
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        db.execute("DELETE FROM sftp_upload_checkpoints WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn list_upload_checkpoints(&self) -> Result<Vec<UploadCheckpoint>> {
        Ok(self.list_upload_checkpoint_states()?.into_iter().map(|(checkpoint, _)| checkpoint).collect())
    }

    pub(crate) fn list_upload_checkpoint_states(&self) -> Result<Vec<(UploadCheckpoint, bool)>> {
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let mut stmt = db.prepare(
            "SELECT id,owner_id,host,port,username,relative_path,remote_stage_name,
                    total_bytes,expected_sha256,offset,created_at_secs,terminal_intent
             FROM sftp_upload_checkpoints ORDER BY created_at_secs,id",
        )?;
        let rows = stmt.query_map([], |row| {
            let terminal: i64 = row.get(11)?;
            if !matches!(terminal, 0 | 1) {
                return Err(rusqlite::Error::InvalidQuery);
            }
            Ok((UploadCheckpoint {
                id: row.get(0)?,
                owner_id: row.get(1)?,
                host: row.get(2)?,
                port: row.get(3)?,
                username: row.get(4)?,
                relative_path: row.get(5)?,
                remote_stage_name: row.get(6)?,
                total_bytes: nonnegative_integer(row, 7)?,
                expected_sha256: row.get(8)?,
                offset: nonnegative_integer(row, 9)?,
                created_at_secs: nonnegative_integer(row, 10)?,
            }, terminal == 1))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Reserve a durable conversation revision and load only this account's
    /// context. No database lock is held while a model generates.
    pub(crate) fn prepare_chat(&self, lease: &ApiLease, id: &str, prompt: &str)
        -> Result<(String, Vec<crate::ai_history::ModelMessage>)>
    {
        use crate::ai_history::{ChatHistory, MAX_CONVERSATIONS};
        let has_vault = self.vault_enabled();
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_storage_lease(&tx, Some(lease), has_vault)?;
        let owner = lease.owner_id();
        let existing: Option<(String, String)> = tx.query_row(
            "SELECT revision,turns_json FROM ai_chat_history WHERE owner_id=?1 AND conversation_id=?2",
            params![owner, id], |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?;
        let (revision, encoded) = match existing {
            Some(value) => value,
            None => {
                let count: i64 = tx.query_row("SELECT COUNT(*) FROM ai_chat_history WHERE owner_id=?1",
                    [owner], |row| row.get(0))?;
                if count >= MAX_CONVERSATIONS as i64 { bail!("Conversation capacity reached; delete a conversation first"); }
                let revision = uuid::Uuid::new_v4().to_string();
                tx.execute("INSERT INTO ai_chat_history(owner_id,conversation_id,revision,turns_json) VALUES (?1,?2,?3,'[]')",
                    params![owner,id,revision])?;
                (revision, "[]".to_owned())
            }
        };
        let history = ChatHistory::from_json(id, &encoded)?;
        let messages = history.prepare(id, prompt).map_err(anyhow::Error::msg)?;
        tx.commit()?;
        Ok((revision, messages))
    }

    /// Compare and replace the exact conversation version used for inference.
    /// A concurrent delete or successful generation invalidates old results.
    pub(crate) fn record_chat(&self, lease: &ApiLease, id: &str, revision: &str,
        prompt: String, answer: String) -> Result<bool>
    {
        let has_vault = self.vault_enabled();
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_storage_lease(&tx, Some(lease), has_vault)?;
        let owner = lease.owner_id();
        let encoded: Option<String> = tx.query_row(
            "SELECT turns_json FROM ai_chat_history WHERE owner_id=?1 AND conversation_id=?2 AND revision=?3",
            params![owner,id,revision], |row| row.get(0),
        ).optional()?;
        let Some(encoded) = encoded else { return Ok(false); };
        let mut history = crate::ai_history::ChatHistory::from_json(id, &encoded)?;
        let initial = if encoded == "[]" && !answer.trim().is_empty() {
            crate::ai_history::initial_title(&prompt)
        } else { String::new() };
        history.record(id.to_owned(), prompt, answer);
        let encoded = history.to_json(id)?;
        let initial = if encoded == "[]" { String::new() } else { initial };
        let next = uuid::Uuid::new_v4().to_string();
        let changed = tx.execute(
            "UPDATE ai_chat_history SET revision=?1,turns_json=?2,updated_at=unixepoch(),title=CASE WHEN title='' THEN ?6 ELSE title END WHERE owner_id=?3 AND conversation_id=?4 AND revision=?5",
            params![next,encoded,owner,id,revision,initial],
        )? == 1;
        tx.commit()?;
        Ok(changed)
    }

    pub(crate) fn delete_chat(&self, lease: &ApiLease, id: &str) -> Result<()> {
        let has_vault = self.vault_enabled();
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_storage_lease(&tx, Some(lease), has_vault)?;
        tx.execute("DELETE FROM ai_chat_history WHERE owner_id=?1 AND conversation_id=?2",
            params![lease.owner_id(),id])?;
        tx.commit()?;
        Ok(())
    }

    /// A bounded, owner-scoped snapshot. Reuse the legacy list wire shape,
    /// including messages, so the React UI can restore without N+1 requests.
    pub(crate) fn list_chat(&self, lease: &ApiLease) -> Result<Vec<crate::ai_history::ConversationView>> {
        let has_vault = self.vault_enabled();
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)?;
        Self::check_storage_lease(&tx, Some(lease), has_vault)?;
        let mut result = Vec::new();
        {
            let mut stmt = tx.prepare("SELECT conversation_id,title,turns_json,updated_at
                FROM ai_chat_history WHERE owner_id=?1 ORDER BY updated_at DESC,conversation_id LIMIT 16")?;
            let mut rows = stmt.query([lease.owner_id()])?;
            while let Some(row) = rows.next()? {
                result.push(crate::ai_history::conversation_view(row.get(0)?, row.get(1)?,
                    &row.get::<_, String>(2)?, row.get(3)?)?);
            }
        }
        tx.commit()?;
        Ok(result)
    }

    pub(crate) fn read_chat(&self, lease: &ApiLease, id: &str)
        -> Result<Option<crate::ai_history::ConversationView>>
    {
        let has_vault = self.vault_enabled();
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)?;
        Self::check_storage_lease(&tx, Some(lease), has_vault)?;
        let row: Option<(String,String,i64)> = tx.query_row(
            "SELECT title,turns_json,updated_at FROM ai_chat_history WHERE owner_id=?1 AND conversation_id=?2",
            params![lease.owner_id(),id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).optional()?;
        let result = row.map(|(title, encoded, updated)| {
            crate::ai_history::conversation_view(id.to_owned(), title, &encoded, updated)
        }).transpose()?;
        tx.commit()?;
        Ok(result)
    }

    pub(crate) fn rename_chat(&self, lease: &ApiLease, id: &str, expected_title: &str, title: &str) -> Result<Option<bool>> {
        if title.len() > 256 || title.chars().any(char::is_control) {
            bail!("Invalid conversation title");
        }
        let has_vault = self.vault_enabled();
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_storage_lease(&tx, Some(lease), has_vault)?;
        // A title-only edit does not invalidate the inference context revision.
        // Never create a conversation merely by renaming an unknown ID.
        let current: Option<String> = tx.query_row(
            "SELECT title FROM ai_chat_history WHERE owner_id=?1 AND conversation_id=?2",
            params![lease.owner_id(),id], |row| row.get(0)).optional()?;
        let result = match current {
            None => None,
            Some(current) if current != expected_title => Some(false),
            Some(_) => {
                tx.execute("UPDATE ai_chat_history SET title=?1,updated_at=unixepoch()
                    WHERE owner_id=?2 AND conversation_id=?3", params![title,lease.owner_id(),id])?;
                Some(true)
            }
        };
        tx.commit()?;
        Ok(result)
    }

    pub(crate) fn managed_profiles(&self) -> Result<(i64, Vec<crate::ai_profiles::ManagedProfile>)> {
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let row: Option<(i64,String)> = db.query_row(
            "SELECT revision, profiles_json FROM ai_managed_profiles WHERE singleton=1",
            [], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
        match row {
            None => Ok((0, Vec::new())),
            Some((revision, encoded)) => {
                if revision <= 0 || encoded.len() > 32768 { bail!("Invalid managed AI registry"); }
                let specs: Vec<crate::ai_profiles::ManagedProfile> = serde_json::from_str(&encoded)?;
                Ok((revision, specs))
            }
        }
    }

    pub(crate) fn replace_managed_profiles(&self, revision: i64,
        specs: &[crate::ai_profiles::ManagedProfile], lease: &ApiLease) -> Result<i64>
    {
        self.require_vault()?;
        let profiles = crate::ai_profiles::ModelProfiles::managed(specs).map_err(anyhow::Error::msg)?;
        let encoded = serde_json::to_string(specs)?;
        if encoded.len() > 32768 { bail!("Managed AI registry too large"); }
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_storage_lease(&tx, Some(lease), true)?;
        let current: Option<i64> = tx.query_row(
            "SELECT revision FROM ai_managed_profiles WHERE singleton=1", [], |row| row.get(0)).optional()?;
        if revision != current.unwrap_or(0) { bail!("Managed AI registry changed; reload"); }
        let next = revision.checked_add(1).ok_or_else(|| anyhow::anyhow!("Registry revision exhausted"))?;
        let infos = profiles.map(|p| p.vault_infos()).unwrap_or_default();
        let records = crate::vault::ai_key_records(&tx)?;
        for info in &infos {
            if records.iter().any(|record| {
                let old = &record.info;
                (old.id == info.id && old != info) ||
                (old.id != info.id && old.provider == info.provider &&
                    old.model == info.model && old.base_url == info.base_url)
            }) { bail!("AI credential binding conflict; delete the obsolete key explicitly"); }
        }
        tx.execute("INSERT INTO ai_managed_profiles(singleton,revision,profiles_json) VALUES (1,?1,?2)
            ON CONFLICT(singleton) DO UPDATE SET revision=excluded.revision,profiles_json=excluded.profiles_json",
            params![next,encoded])?;
        tx.execute("INSERT INTO audit_log(action,outcome) VALUES ('ai.profiles.replace','success')",[])?;
        tx.commit()?;
        Ok(next)
    }

    pub fn list_routes(&self) -> Result<Vec<ModelRoute>> {
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let mut stmt = db.prepare("SELECT mode, provider, model, approval FROM ai_routes ORDER BY mode")?;
        let rows = stmt.query_map([], |row| {
            Ok(ModelRoute {
                mode: row.get(0)?,
                provider: row.get(1)?,
                model: row.get(2)?,
                approval: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn save_route(&self, route: &ModelRoute) -> Result<()> {
        self.save_route_inner(route, None)
    }

    pub(crate) fn save_route_checked(&self, route: &ModelRoute, lease: &ApiLease) -> Result<()> {
        self.save_route_inner(route, Some(lease))
    }

    fn save_route_inner(&self, route: &ModelRoute, lease: Option<&ApiLease>) -> Result<()> {
        route.validate()?;
        let has_vault = self.vault_enabled();
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_storage_lease(&tx, lease, has_vault)?;
        tx.execute(
            "INSERT INTO ai_routes (mode,provider,model,approval) VALUES (?1,?2,?3,?4)
             ON CONFLICT(mode) DO UPDATE SET
               provider=excluded.provider, model=excluded.model, approval=excluded.approval",
            params![route.mode, route.provider, route.model, route.approval],
        )?;
        tx.execute(
            "INSERT INTO audit_log (action, outcome) VALUES ('ai.route.update', 'success')",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Remove a saved route. Chat returns to its explicitly configured default;
    /// other modes become unconfigured. No provider call is made here.
    pub(crate) fn delete_route_checked(&self, mode: &str, lease: &ApiLease) -> Result<()> {
        if !crate::ai_profiles::TASK_MODES.contains(&mode) { bail!("Unsupported AI task mode"); }
        let has_vault = self.vault_enabled();
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_storage_lease(&tx, Some(lease), has_vault)?;
        tx.execute("DELETE FROM ai_routes WHERE mode=?1", [mode])?;
        tx.execute("INSERT INTO audit_log (action, outcome) VALUES ('ai.route.delete', 'success')", [])?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_route(&self, mode: &str) -> Result<Option<ModelRoute>> {
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        Ok(db
            .query_row(
                "SELECT mode,provider,model,approval FROM ai_routes WHERE mode=?1",
                [mode],
                |row| {
                    Ok(ModelRoute {
                        mode: row.get(0)?,
                        provider: row.get(1)?,
                        model: row.get(2)?,
                        approval: row.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    /// This check intentionally refuses unknown *and* changed keys.
    pub fn check_ssh_host_key(&self, observed: &ObservedHostKey) -> Result<HostTrust> {
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let saved: Option<(String, Vec<u8>)> = db
            .query_row(
                "SELECT algorithm, public_key FROM ssh_host_keys WHERE host=?1 AND port=?2",
                params![observed.host, observed.port],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        Ok(match saved {
            None => HostTrust::Unknown,
            Some((algorithm, key)) if algorithm == observed.algorithm
                && bool::from(key.ct_eq(&observed.public_key)) => HostTrust::Trusted,
            Some(_) => HostTrust::Changed,
        })
    }

    /// Atomic insert only: a changed key can never silently replace a pin.
    /// The caller must first verify the observed fingerprint out of band.
    pub fn pin_ssh_host_key(&self, observed: &ObservedHostKey) -> Result<PinResult> {
        self.pin_host_key_inner(observed, None)
    }

    pub(crate) fn pin_ssh_host_key_checked(&self, observed: &ObservedHostKey, lease: &ApiLease) -> Result<PinResult> {
        self.pin_host_key_inner(observed, Some(lease))
    }

    fn pin_host_key_inner(&self, observed: &ObservedHostKey, lease: Option<&ApiLease>) -> Result<PinResult> {
        // Read vault state before acquiring the database mutex. Startup
        // enable_vault takes vault -> db; no transaction may reverse it.
        let has_vault = self.vault_enabled();
        let mut db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::check_storage_lease(&tx, lease, has_vault)?;
        let inserted = tx.execute(
            "INSERT INTO ssh_host_keys(host,port,algorithm,public_key,fingerprint_sha256)
             VALUES (?1,?2,?3,?4,?5) ON CONFLICT(host,port) DO NOTHING",
            params![
                observed.host, observed.port, observed.algorithm,
                observed.public_key, observed.fingerprint_sha256
            ],
        )?;
        let result = if inserted == 1 {
            tx.execute(
                "INSERT INTO audit_log(action,outcome) VALUES ('ssh.host_key.pin','success')",
                [],
            )?;
            PinResult::Added
        } else {
            let (algorithm, key): (String, Vec<u8>) = tx.query_row(
                "SELECT algorithm, public_key FROM ssh_host_keys WHERE host=?1 AND port=?2",
                params![observed.host, observed.port],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            if algorithm == observed.algorithm && bool::from(key.ct_eq(&observed.public_key)) {
                PinResult::AlreadyTrusted
            } else {
                tx.execute(
                    "INSERT INTO audit_log(action,outcome) VALUES ('ssh.host_key.pin','rejected_change')",
                    [],
                )?;
                PinResult::Changed
            }
        };
        tx.commit()?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn upgrades_existing_upload_rows_to_reserved_legacy_owner_without_losing_progress() {
        let dir = std::env::temp_dir().join(format!("winkterm-owner-migration-{}.db", uuid::Uuid::new_v4()));
        {
            let db = Connection::open(&dir).unwrap();
            db.execute_batch(
                "CREATE TABLE sftp_upload_checkpoints (
                    id TEXT PRIMARY KEY NOT NULL,
                    host TEXT NOT NULL,
                    port INTEGER NOT NULL,
                    username TEXT NOT NULL,
                    relative_path TEXT NOT NULL,
                    remote_stage_name TEXT NOT NULL,
                    total_bytes INTEGER NOT NULL,
                    expected_sha256 TEXT NOT NULL,
                    offset INTEGER NOT NULL,
                    created_at_secs INTEGER NOT NULL
                );
                INSERT INTO sftp_upload_checkpoints VALUES (
                    '11111111-1111-4111-8111-111111111111',
                    'example.org', 22, 'alice', 'docs/report.bin',
                    '.winkterm-upload-11111111-1111-4111-8111-111111111111.part',
                    1024, 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',
                    512, 1700000000
                );"
            ).unwrap();
        }
        {
            let store = Store::open(&dir).unwrap();
            let rows = store.list_upload_checkpoints().unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].owner_id, "legacy-admin");
            assert_eq!(rows[0].offset, 512);
            assert_eq!(rows[0].total_bytes, 1024);
        }
        // Reopening must not re-apply ALTER TABLE or modify old data.
        {
            let store = Store::open(&dir).unwrap();
            assert_eq!(store.list_upload_checkpoints().unwrap()[0].owner_id, "legacy-admin");
        }
        let _ = std::fs::remove_file(dir);
    }

    #[test]
    fn sqlite_unsigned_integer_conversion_rejects_negative_and_noninteger() {
        let db = Connection::open_in_memory().unwrap();
        for value in [0_i64, 1, i64::MAX] {
            let read = db.query_row("SELECT ?1", [value], |row| nonnegative_integer(row, 0)).unwrap();
            assert_eq!(read, u64::try_from(value).unwrap());
        }
        assert!(matches!(
            db.query_row("SELECT -1", [], |row| nonnegative_integer(row, 0)),
            Err(rusqlite::Error::IntegralValueOutOfRange(0, -1))
        ));
        assert!(db.query_row("SELECT '1'", [], |row| nonnegative_integer(row, 0)).is_err());
        assert!(db.query_row("SELECT NULL", [], |row| nonnegative_integer(row, 0)).is_err());
        assert!(db.query_row("SELECT 1.5", [], |row| nonnegative_integer(row, 0)).is_err());
    }

    #[test]
    fn owner_checkpoint_survives_database_reopen() {
        let dbfile = std::env::temp_dir().join(format!("winkterm-owner-{}.db", uuid::Uuid::new_v4()));
        let checkpoint = UploadCheckpoint {
            id: uuid::Uuid::new_v4().to_string(),
            owner_id: "alice".into(),
            host: "example.org".into(),
            port: 22,
            username: "remote".into(),
            relative_path: "notes.txt".into(),
            remote_stage_name: "stage.part".into(),
            total_bytes: 100,
            expected_sha256: "a".repeat(64),
            offset: 0,
            created_at_secs: 1700000000,
        };
        {
            let store = Store::open(&dbfile).unwrap();
            store.save_upload_checkpoint(&checkpoint).unwrap();
        }
        {
            let store = Store::open(&dbfile).unwrap();
            assert_eq!(store.list_upload_checkpoints().unwrap(), vec![checkpoint]);
        }
        let _ = std::fs::remove_file(dbfile);
    }

    #[test]
    fn route_persistence_and_validation() {
        let store = Store::in_memory().unwrap();
        let route = ModelRoute {
            mode: "reviewer".into(),
            provider: "ollama".into(),
            model: "qwen3".into(),
            approval: "read_only".into(),
        };
        store.save_route(&route).unwrap();
        assert_eq!(store.get_route("reviewer").unwrap(), Some(route));
        assert_eq!(store.list_routes().unwrap().len(), 1);
    }

    #[test]
    fn host_keys_must_be_explicitly_pinned_and_never_overwritten() {
        let store = Store::in_memory().unwrap();
        let first = ObservedHostKey::from_key(
            "server.example".into(), 2222, "Ed25519".into(), b"first".to_vec(),
        );
        let changed = ObservedHostKey::from_key(
            "server.example".into(), 2222, "Ed25519".into(), b"attacker".to_vec(),
        );
        assert_eq!(store.check_ssh_host_key(&first).unwrap(), HostTrust::Unknown);
        assert_eq!(store.pin_ssh_host_key(&first).unwrap(), PinResult::Added);
        assert_eq!(store.check_ssh_host_key(&first).unwrap(), HostTrust::Trusted);
        assert_eq!(store.pin_ssh_host_key(&first).unwrap(), PinResult::AlreadyTrusted);
        assert_eq!(store.check_ssh_host_key(&changed).unwrap(), HostTrust::Changed);
        assert_eq!(store.pin_ssh_host_key(&changed).unwrap(), PinResult::Changed);
        assert_eq!(store.check_ssh_host_key(&first).unwrap(), HostTrust::Trusted);
    }

    #[test]
    fn automatic_tools_are_rejected_until_policy_is_implemented() {
        let bad = ModelRoute {
            mode: "craft".into(),
            provider: "openai".into(),
            model: "gpt".into(),
            approval: "auto".into(),
        };
        assert!(bad.validate().is_err());
    }
}


#[cfg(test)]
mod api_token_tests {
    use super::*;
    use crate::config::{parse_rbac_accounts, Config};

    fn setup() -> (Store, Config) {
        let cfg = Config {
            bind: "127.0.0.1:8000".parse().unwrap(),
            access_key: "old-global-key-123456".into(),
            allowed_origins: vec!["http://localhost:3000".into()],
            database_path: ":memory:".into(),
            rbac_accounts: Some(parse_rbac_accounts(&serde_json::json!([
                {"id":"root","role":"admin","token":"A".repeat(40)},
                {"id":"backup","role":"admin","token":"B".repeat(40)},
                {"id":"alice","role":"operator","token":"C".repeat(40)}
            ]).to_string()).unwrap()),
        };
        (Store::in_memory().unwrap(), cfg)
    }

    #[test]
    fn rotation_persists_only_digest_and_revocation_is_idempotent() {
        let (store, cfg) = setup();
        let hash = [0x37; 32];
        store.rotate_api_token(&cfg, "alice", hash).unwrap();
        let state = store.list_api_token_overrides().unwrap();
        assert_eq!(state.len(), 1);
        assert_eq!(state[0].token_hash, Some(hash));
        assert!(!state[0].revoked);
        store.revoke_api_token(&cfg, "alice").unwrap();
        store.revoke_api_token(&cfg, "alice").unwrap();
        assert!(store.list_api_token_overrides().unwrap()[0].revoked);
        store.rotate_api_token(&cfg, "alice", [0x42; 32]).unwrap();
        let state = store.list_api_token_overrides().unwrap();
        assert_eq!(state[0].token_hash, Some([0x42; 32]));
        assert!(!state[0].revoked);
    }

    #[test]
    fn token_override_and_revoke_survive_sqlite_restart() {
        let (_, cfg) = setup();
        let path = std::env::temp_dir()
            .join(format!("winkterm-token-lifecycle-{}.sqlite3", uuid::Uuid::new_v4()));
        let first = [0x61; 32];
        {
            let store = Store::open(&path).unwrap();
            store.rotate_api_token(&cfg, "alice", first).unwrap();
            store.revoke_api_token(&cfg, "alice").unwrap();
        }
        {
            let store = Store::open(&path).unwrap();
            let state = store.list_api_token_overrides().unwrap();
            let alice = state.iter().find(|v| v.user_id == "alice").unwrap();
            assert_eq!(alice.token_hash, Some(first));
            assert!(alice.revoked);
            store.rotate_api_token(&cfg, "alice", [0x72; 32]).unwrap();
        }
        {
            let store = Store::open(&path).unwrap();
            let state = store.list_api_token_overrides().unwrap();
            let alice = state.iter().find(|v| v.user_id == "alice").unwrap();
            assert_eq!(alice.token_hash, Some([0x72; 32]));
            assert!(!alice.revoked);
        }
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn last_active_admin_cannot_be_revoked() {
        let (store, cfg) = setup();
        store.revoke_api_token(&cfg, "backup").unwrap();
        assert!(store.revoke_api_token(&cfg, "root").is_err());
        let accounts = store.list_api_accounts(&cfg).unwrap();
        assert!(!accounts.iter().find(|a| a.user_id == "root").unwrap().revoked);
    }

    #[test]
    fn checked_mutations_reject_stale_or_wrong_admin_and_duplicate_digests() {
        use sha2::{Digest, Sha256};
        let (store, cfg) = setup();
        let root: [u8; 32] = Sha256::digest("A".repeat(40).as_bytes()).into();
        let backup: [u8; 32] = Sha256::digest("B".repeat(40).as_bytes()).into();
        let alice: [u8; 32] = Sha256::digest("C".repeat(40).as_bytes()).into();
        assert!(store.rotate_api_token_checked(&cfg, "root", &root, "alice", backup).is_err());
        assert!(store.list_api_token_overrides().unwrap().is_empty());
        assert!(store.revoke_api_token_checked(&cfg, "alice", &alice, "root")
            .unwrap_err().is::<StaleAdminAuthorization>());
        assert!(store.revoke_api_token_checked(&cfg, "backup", &root, "alice")
            .unwrap_err().is::<StaleAdminAuthorization>());
        let fresh: [u8; 32] = Sha256::digest("D".repeat(40).as_bytes()).into();
        store.rotate_api_token_checked(&cfg, "root", &root, "root", fresh).unwrap();
        assert!(store.revoke_api_token_checked(&cfg, "root", &root, "alice")
            .unwrap_err().is::<StaleAdminAuthorization>());
        assert!(store.rotate_api_token_checked(&cfg, "root", &root, "backup", [9;32])
            .unwrap_err().is::<StaleAdminAuthorization>());
        assert!(crate::auth::principal_for_digest_live(&alice, &cfg, &store).is_some());
        store.revoke_api_token_checked(&cfg, "root", &fresh, "backup").unwrap();
        assert!(store.rotate_api_token_checked(&cfg, "backup", &backup, "root", [8;32])
            .unwrap_err().is::<StaleAdminAuthorization>());
        assert!(store.revoke_api_token_checked(&cfg, "root", &fresh, "root").is_err());
        assert_eq!(crate::auth::principal_for_digest_live(&fresh, &cfg, &store).unwrap().id, "root");
    }

    #[test]
    fn mutation_returns_exact_displaced_digest_not_replacement() {
        let (store, cfg) = setup();
        let accounts = cfg.rbac_accounts.as_ref().unwrap();
        let root = accounts[0].token_hash;
        let original = accounts[2].token_hash;
        assert_eq!(store.rotate_api_token_checked(&cfg, "root", &root, "alice", [7;32]).unwrap(), Some(original));
        assert_eq!(store.rotate_api_token_checked(&cfg, "root", &root, "alice", [8;32]).unwrap(), Some([7;32]));
        assert_eq!(store.revoke_api_token_checked(&cfg, "root", &root, "alice").unwrap(), Some([8;32]));
        assert_eq!(store.revoke_api_token_checked(&cfg, "root", &root, "alice").unwrap(), None);
    }

    #[test]
    fn simultaneous_mutual_admin_revocation_has_exactly_one_winner() {
        use sha2::{Digest, Sha256};
        let (store, cfg) = setup();
        let store = Arc::new(store);
        let cfg = Arc::new(cfg);
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let handles: Vec<_> = [("root", "backup", "A"), ("backup", "root", "B")]
            .into_iter().map(|(actor, target, key)| {
                let store = store.clone();
                let cfg = cfg.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    let digest: [u8; 32] = Sha256::digest(key.repeat(40).as_bytes()).into();
                    // Both requests pass initial authentication before
                    // either can enter the immediate transaction.
                    assert_eq!(crate::auth::principal_for_digest_live(&digest, &cfg, &store).unwrap().id, actor);
                    barrier.wait();
                    store.revoke_api_token_checked(&cfg, actor, &digest, target)
                })
            }).collect();
        let outcomes: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(outcomes.iter().filter(|r| r.is_ok()).count(), 1);
        assert!(outcomes.iter().filter_map(|r| r.as_ref().err()).all(|e| e.is::<StaleAdminAuthorization>()));
        assert_eq!(store.list_api_accounts(&cfg).unwrap().iter()
            .filter(|a| a.role == "admin" && !a.revoked).count(), 1);
    }

    #[test]
    fn ambiguous_effective_token_fails_closed() {
        let (store, cfg) = setup();
        let digest = cfg.rbac_accounts.as_ref().unwrap()[0].token_hash;
        // Simulate a historical inconsistent database, bypassing the
        // checked mutation deliberately for this regression fixture.
        store.db.lock().unwrap().execute(
            "INSERT INTO api_token_overrides(user_id,token_sha256,revoked) VALUES ('alice',?1,0)",
            [&digest[..]],
        ).unwrap();
        assert!(crate::auth::principal_for_digest_live(&digest, &cfg, &store).is_none());
        assert!(store.revoke_api_token_checked(&cfg, "root", &digest, "backup")
            .unwrap_err().is::<StaleAdminAuthorization>());
    }

    #[test]
    fn legacy_single_key_mode_cannot_manage_users() {
        let (store, mut cfg) = setup();
        cfg.rbac_accounts = None;
        assert!(store.revoke_api_token(&cfg, "alice").is_err());
        assert!(store.rotate_api_token(&cfg, "alice", [0; 32]).is_err());
        assert!(store.list_api_accounts(&cfg).is_err());
    }
}


#[cfg(test)]
mod vault_storage_tests {
    use super::*;
    use zeroize::Zeroizing;

    fn meta(user: &str) -> CredentialInfo {
        CredentialInfo {
            id: uuid::Uuid::new_v4().to_string(), owner_id: user.into(),
            label: "Lab host".into(), host: "example.org".into(),
            port: 22, username: "remote".into(), auth_type: "password".into(),
        }
    }

    #[test]
    fn encrypted_credentials_are_owner_scoped_and_secret_free_on_list() {
        let store = Store::in_memory().unwrap();
        let info = meta("alice");
        let secret = SshCredential::Password(Zeroizing::new("Never log this password".into()));
        assert!(store.save_ssh_credential(&info, &secret).is_err());
        store.enable_vault(VaultKey::from_bytes([9; 32])).unwrap();
        store.save_ssh_credential(&info, &secret).unwrap();
        let alice = store.list_ssh_credentials("alice").unwrap();
        assert_eq!(alice.len(), 1);
        assert!(store.list_ssh_credentials("bob").unwrap().is_empty());
        assert!(!serde_json::to_string(&alice).unwrap().contains("Never log"));
        let target = SshTarget { host: "example.org".into(), port: 22 };
        assert!(store.load_ssh_credential("bob", &info.id, &target, "remote").unwrap().is_none());
        assert!(store.load_ssh_credential("alice", &info.id, &target, "root").unwrap().is_none());
        match store.load_ssh_credential("alice", &info.id, &target, "remote").unwrap().unwrap() {
            SshCredential::Password(password) => assert_eq!(password.as_str(), "Never log this password"),
            _ => panic!("Wrong saved credential type"),
        }
        let db = store.db.lock().unwrap();
        let raw: Vec<u8> = db.query_row(
            "SELECT ciphertext FROM ssh_saved_credentials WHERE id=?1",
            [&info.id], |row| row.get(0),
        ).unwrap();
        assert!(!raw.windows(b"Never log".len()).any(|b| b == b"Never log"));
        drop(db);
        assert!(!store.delete_ssh_credential("bob", &info.id).unwrap());
        assert!(store.delete_ssh_credential("alice", &info.id).unwrap());
        assert!(!store.delete_ssh_credential("alice", &info.id).unwrap());
    }

    #[test]
    fn tampered_record_prevents_vault_startup() {
        let file = std::env::temp_dir().join(
            format!("winkterm-tampered-vault-{}.sqlite3", uuid::Uuid::new_v4())
        );
        {
            let store = Store::open(&file).unwrap();
            store.enable_vault(VaultKey::from_bytes([8; 32])).unwrap();
            store.save_ssh_credential(&meta("alice"), &SshCredential::Password(
                Zeroizing::new("fixture secret".into())
            )).unwrap();
            store.db.lock().unwrap().execute(
                "UPDATE ssh_saved_credentials SET label='tampered'", []
            ).unwrap();
        }
        {
            let store = Store::open(&file).unwrap();
            assert!(store.enable_vault(VaultKey::from_bytes([8; 32])).is_err());
            assert!(!store.vault_enabled());
        }
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn saved_ciphertext_survives_restart_but_wrong_key_cannot_unlock() {
        let file = std::env::temp_dir().join(
            format!("winkterm-ssh-vault-{}.sqlite3", uuid::Uuid::new_v4())
        );
        let info = meta("alice");
        {
            let store = Store::open(&file).unwrap();
            store.enable_vault(VaultKey::from_bytes([8; 32])).unwrap();
            store.save_ssh_credential(&info, &SshCredential::Password(
                Zeroizing::new("persisted secret".into())
            )).unwrap();
        }
        let target = SshTarget { host: "example.org".into(), port: 22 };
        {
            let store = Store::open(&file).unwrap();
            assert!(store.enable_vault(VaultKey::from_bytes([2; 32])).is_err());
            assert!(!store.vault_enabled());
            assert!(store.load_ssh_credential("alice", &info.id, &target, "remote").is_err());
            assert!(store.save_ssh_credential(&meta("alice"), &SshCredential::Password(
                Zeroizing::new("must not create a mixed-key vault".into())
            )).is_err());
        }
        {
            let store = Store::open(&file).unwrap();
            store.enable_vault(VaultKey::from_bytes([8; 32])).unwrap();
            assert!(store.load_ssh_credential("alice", &info.id, &target, "remote").unwrap().is_some());
        }
        let _ = std::fs::remove_file(file);
    }
}

#[cfg(test)]
mod auth_contention_tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn sqlite_lock_does_not_block_health_or_auth_deadline() {
        use axum::{body::Body, http::{Request, StatusCode}};
        use tower::ServiceExt;
        use crate::{server::{router, AppState}, terminal::Sessions,
            ssh_terminal::RemoteSessions, sftp_chunk::UploadRegistry, tickets::Tickets};
        let cfg = Arc::new(Config {
            bind: "127.0.0.1:0".parse().unwrap(),
            access_key: "fixture-secret-over-16".into(), allowed_origins: vec![],
            database_path: ":memory:".into(), rbac_accounts: None,
        });
        let store = Arc::new(Store::in_memory().unwrap());
        let app = router(AppState {
            config: cfg, store: store.clone(), sessions: Arc::new(Sessions::default()),
            ssh_sessions: Arc::new(RemoteSessions::default()),
            upload_sessions: Arc::new(UploadRegistry::default()), tickets: Arc::new(Tickets::default()),
        });
        let held = store.clone();
        let (locked_tx, locked_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let holder = std::thread::spawn(move || {
            let _db = held.db.lock().unwrap();
            let _ = locked_tx.send(());
            // Also releases on test unwind when release_tx drops.
            let _ = release_rx.recv_timeout(std::time::Duration::from_secs(15));
        });
        // OS thread creation is test setup, not the request deadline.
        // Wait for the lock before starting either timed request.
        locked_rx.recv_timeout(std::time::Duration::from_secs(30)).expect("fixture lock readiness");
        let auth = tokio::spawn(app.clone().oneshot(Request::builder().uri("/api/auth/status")
            .header("x-access-key", "fixture-secret-over-16").body(Body::empty()).unwrap()));
        // Prove the auth worker was admitted before issuing health.
        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            while store.auth_slots.available_permits() == 64 { tokio::task::yield_now().await; }
        }).await.unwrap();
        let health = tokio::time::timeout(std::time::Duration::from_millis(500),
            app.oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())).await.unwrap().unwrap();
        assert_eq!(health.status(), StatusCode::OK);
        let result = tokio::time::timeout(std::time::Duration::from_secs(4), auth).await.unwrap().unwrap().unwrap();
        assert_eq!(result.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(store.auth_slots.available_permits(), 63);
        release_tx.send(()).unwrap();
        holder.join().unwrap();
    }
}

#[cfg(test)]
mod checked_storage_tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use zeroize::Zeroizing;

    #[test]
    fn stale_lease_cannot_write_vault_or_ai_routes_after_rotation() {
        let cfg = Arc::new(Config {
            bind: "127.0.0.1:0".parse().unwrap(), access_key: String::new(),
            allowed_origins: vec![], database_path: ":memory:".into(),
            rbac_accounts: Some(crate::config::parse_rbac_accounts(&serde_json::json!([
                {"id":"root","role":"admin","token":"A".repeat(40)},
                {"id":"alice","role":"operator","token":"B".repeat(40)}
            ]).to_string()).unwrap()),
        });
        let store = Arc::new(Store::in_memory().unwrap());
        store.enable_vault(VaultKey::from_bytes([9;32])).unwrap();
        let digest = |c: &str| -> [u8;32] { Sha256::digest(c.repeat(40).as_bytes()).into() };
        let lease = |hash: [u8;32], role: Role| {
            let principal = crate::auth::principal_for_digest_live(&hash, &cfg, &store).unwrap();
            ApiLease::new(cfg.clone(), store.clone(), &principal, hash, role)
        };
        let alice = lease(digest("B"), Role::Operator);
        let root = lease(digest("A"), Role::Admin);
        let info = CredentialInfo {
            id: uuid::Uuid::new_v4().to_string(), owner_id: "alice".into(),
            label: "fixture".into(), host: "example.org".into(), port: 22,
            username: "remote".into(), auth_type: "password".into(),
        };
        let secret = SshCredential::Password(Zeroizing::new("fixture password".into()));
        store.save_ssh_credential_checked(&info, &secret, &alice).unwrap();
        assert!(store.rename_ssh_credential_checked(&info.id, "fixture", "foreign", &root).unwrap().is_none());
        let original = {
            let db = store.db.lock().unwrap();
            db.query_row("SELECT nonce,ciphertext FROM ssh_saved_credentials WHERE id=?1",
                [&info.id], |r| Ok((r.get::<_,Vec<u8>>(0)?,r.get::<_,Vec<u8>>(1)?))).unwrap()
        };
        assert!(store.rename_ssh_credential_checked(&info.id, "fixture", "", &alice).is_err());
        assert_eq!(store.list_ssh_credentials("alice").unwrap()[0].label, "fixture");
        let renamed = store.rename_ssh_credential_checked(&info.id, "fixture", "Renamed fixture", &alice)
            .unwrap().unwrap();
        assert_eq!(renamed.id, info.id);
        assert_eq!(renamed.host, info.host);
        assert_eq!(renamed.port, info.port);
        assert_eq!(renamed.username, info.username);
        assert_eq!(renamed.auth_type, info.auth_type);
        let updated = {
            let db = store.db.lock().unwrap();
            db.query_row("SELECT nonce,ciphertext FROM ssh_saved_credentials WHERE id=?1",
                [&info.id], |r| Ok((r.get::<_,Vec<u8>>(0)?,r.get::<_,Vec<u8>>(1)?))).unwrap()
        };
        assert_ne!(original.0, updated.0);
        assert_ne!(original.1, updated.1);
        let key = store.require_vault().unwrap();
        assert!(key.open(&info, &updated.0, &updated.1).is_err());
        assert!(key.open(&renamed, &original.0, &original.1).is_err());
        let target = SshTarget {host:info.host.clone(),port:info.port};
        match store.load_ssh_credential("alice", &info.id, &target, &info.username).unwrap().unwrap() {
            SshCredential::Password(password) => assert_eq!(password.as_str(), "fixture password"),
            _ => panic!("Wrong saved credential type"),
        }
        assert!(store.rename_ssh_credential_checked(&info.id, "fixture", "stale", &alice).is_err());
        assert_eq!(store.list_ssh_credentials("alice").unwrap()[0].label, "Renamed fixture");
        store.rotate_api_token(&cfg, "alice", digest("C")).unwrap();
        assert!(store.rename_ssh_credential_checked(&info.id, "Renamed fixture", "stale lease", &alice)
            .unwrap_err().is::<StaleStorageAuthorization>());
        assert!(store.delete_ssh_credential_checked("alice", &info.id, &alice)
            .unwrap_err().is::<StaleStorageAuthorization>());
        let mut second = info.clone();
        second.id = uuid::Uuid::new_v4().to_string();
        assert!(store.save_ssh_credential_checked(&second, &secret, &alice)
            .unwrap_err().is::<StaleStorageAuthorization>());
        assert_eq!(store.list_ssh_credentials("alice").unwrap().len(), 1);
        let fresh = lease(digest("C"), Role::Operator);
        let mut replacement = renamed.clone();
        replacement.id = uuid::Uuid::new_v4().to_string();
        replacement.label = "Replacement".into();
        replacement.host = "new.example.org".into();
        let new_secret = SshCredential::Password(Zeroizing::new("replacement password".into()));
        let pin = crate::ssh::ObservedHostKey::from_key(replacement.host.clone(), 22,
            "Ed25519".into(), b"fixture host key".to_vec());
        assert!(store.replace_ssh_credential_checked(&info.id, &renamed.label, &replacement,
            &new_secret, &pin.fingerprint_sha256, &fresh).is_err());
        store.pin_ssh_host_key(&pin).unwrap();
        assert!(store.replace_ssh_credential_checked(&info.id, &renamed.label, &replacement,
            &new_secret, &pin.fingerprint_sha256, &alice).unwrap_err().is::<StaleStorageAuthorization>());
        assert!(store.replace_ssh_credential_checked(&info.id, "stale", &replacement,
            &new_secret, &pin.fingerprint_sha256, &fresh).is_err());
        assert_eq!(store.list_ssh_credentials("alice").unwrap()[0].id, info.id);
        // Force a duplicate ID on insert after delete; the transaction must restore the source.
        let mut collision = replacement.clone();
        collision.id = uuid::Uuid::new_v4().to_string();
        store.save_ssh_credential_checked(&collision, &new_secret, &fresh).unwrap();
        assert!(store.replace_ssh_credential_checked(&info.id, &renamed.label, &collision,
            &new_secret, &pin.fingerprint_sha256, &fresh).is_err());
        assert_eq!(store.list_ssh_credentials("alice").unwrap().len(), 2);
        assert!(store.load_ssh_credential("alice", &info.id, &target, &info.username).unwrap().is_some());
        assert!(store.delete_ssh_credential_checked("alice", &collision.id, &fresh).unwrap());
        // Capacity stays constant even when all 12 slots are occupied.
        let mut fillers = Vec::new();
        for _ in 0..11 {
            let mut filler = replacement.clone();
            filler.id = uuid::Uuid::new_v4().to_string();
            store.save_ssh_credential_checked(&filler, &new_secret, &fresh).unwrap();
            fillers.push(filler.id);
        }
        let updated = store.replace_ssh_credential_checked(&info.id, &renamed.label, &replacement,
            &new_secret, &pin.fingerprint_sha256, &fresh).unwrap().unwrap();
        assert_eq!(updated.id, replacement.id);
        assert_eq!(store.list_ssh_credentials("alice").unwrap().len(), 12);
        assert!(store.load_ssh_credential("alice", &info.id, &target, &info.username).unwrap().is_none());
        let new_target = SshTarget {host:replacement.host.clone(),port:22};
        match store.load_ssh_credential("alice", &replacement.id, &new_target, &replacement.username).unwrap().unwrap() {
            SshCredential::Password(password) => assert_eq!(password.as_str(), "replacement password"),
            _ => panic!("Wrong saved credential type"),
        }
        assert!(store.replace_ssh_credential_checked(&info.id, &renamed.label, &replacement,
            &new_secret, &pin.fingerprint_sha256, &fresh).unwrap().is_none());
        for id in fillers { assert!(store.delete_ssh_credential_checked("alice", &id, &fresh).unwrap()); }
        assert!(store.delete_ssh_credential_checked("alice", &replacement.id, &fresh).unwrap());
        let route = ModelRoute { mode: "chat".into(), provider: "ollama".into(),
            model: "fixture".into(), approval: "read_only".into() };
        let ai = crate::vault::AiKeyInfo {id:uuid::Uuid::new_v4().to_string(),provider:"openai".into(),
            model:"fixture".into(),base_url:"https://example.test/v1".into()};
        store.save_ai_key_checked(&ai,"fixture-secret",&root).unwrap();
        store.rotate_api_token(&cfg, "root", digest("D")).unwrap();
        assert!(store.save_ai_key_checked(&ai,"replacement",&root).unwrap_err().is::<StaleStorageAuthorization>());
        assert!(store.delete_ai_key_checked(&ai.id,&root).unwrap_err().is::<StaleStorageAuthorization>());
        assert!(store.load_ai_key_checked(&ai,&root).unwrap_err().is::<StaleStorageAuthorization>());
        assert!(store.save_route_checked(&route, &root).unwrap_err().is::<StaleStorageAuthorization>());
        assert!(store.list_routes().unwrap().is_empty());
        let fresh_root = lease(digest("D"), Role::Admin);
        store.save_route_checked(&route, &fresh_root).unwrap();
        assert_eq!(store.list_routes().unwrap(), vec![route]);
        assert_eq!(store.load_ai_key_checked(&ai,&fresh_root).unwrap().unwrap().as_str(),"fixture-secret");
        store.save_ai_key_checked(&ai,"replacement",&fresh_root).unwrap();
        assert_eq!(store.load_ai_key_checked(&ai,&fresh_root).unwrap().unwrap().as_str(),"replacement");
        store.delete_ai_key_checked(&ai.id,&fresh_root).unwrap();
        assert!(store.load_ai_key_checked(&ai,&fresh_root).unwrap().is_none());
    }
}

#[cfg(test)]
mod host_pin_transaction_tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn stale_admin_cannot_pin_or_change_host_trust() {
        let cfg = Arc::new(Config {
            bind: "127.0.0.1:0".parse().unwrap(), access_key: String::new(),
            allowed_origins: vec![], database_path: ":memory:".into(),
            rbac_accounts: Some(crate::config::parse_rbac_accounts(&serde_json::json!([
                {"id":"root","role":"admin","token":"A".repeat(40)},
                {"id":"backup","role":"admin","token":"B".repeat(40)}
            ]).to_string()).unwrap()),
        });
        let store = Arc::new(Store::in_memory().unwrap());
        let old: [u8;32] = Sha256::digest("A".repeat(40).as_bytes()).into();
        let fresh: [u8;32] = Sha256::digest("C".repeat(40).as_bytes()).into();
        let principal = crate::auth::principal_for_digest_live(&old, &cfg, &store).unwrap();
        let lease = ApiLease::new(cfg.clone(), store.clone(), &principal, old, Role::Admin);
        let first = ObservedHostKey::from_key("example.org".into(), 22, "Ed25519".into(), b"first".to_vec());
        let changed = ObservedHostKey::from_key("example.org".into(), 22, "Ed25519".into(), b"changed".to_vec());
        let other = ObservedHostKey::from_key("other.example.org".into(), 22, "Ed25519".into(), b"other".to_vec());
        assert_eq!(store.pin_ssh_host_key_checked(&first, &lease).unwrap(), PinResult::Added);
        store.rotate_api_token(&cfg, "root", fresh).unwrap();
        for key in [&first, &changed, &other] {
            assert!(store.pin_ssh_host_key_checked(key, &lease).unwrap_err().is::<StaleStorageAuthorization>());
        }
        assert_eq!(store.check_ssh_host_key(&first).unwrap(), HostTrust::Trusted);
        assert_eq!(store.check_ssh_host_key(&other).unwrap(), HostTrust::Unknown);
        let principal = crate::auth::principal_for_digest_live(&fresh, &cfg, &store).unwrap();
        let lease = ApiLease::new(cfg.clone(), store.clone(), &principal, fresh, Role::Admin);
        assert_eq!(store.pin_ssh_host_key_checked(&first, &lease).unwrap(), PinResult::AlreadyTrusted);
        assert_eq!(store.pin_ssh_host_key_checked(&changed, &lease).unwrap(), PinResult::Changed);
        assert_eq!(store.check_ssh_host_key(&first).unwrap(), HostTrust::Trusted);
        assert_eq!(store.pin_ssh_host_key_checked(&other, &lease).unwrap(), PinResult::Added);
    }

    #[test]
    fn sqlite_busy_does_not_publish_partial_host_pin_or_audit() {
        // A second connection is a deliberate contention fixture, not a
        // supported way to modify a running production database.
        let dir = std::env::temp_dir().join(format!("winkterm-busy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
        }
        let _cleanup = Cleanup(dir.clone());
        let path = dir.join("fixture.sqlite3");
        let store = Store::open(&path).unwrap();
        let timeout: i64 = store.db.lock().unwrap().query_row("PRAGMA busy_timeout", [], |row| row.get(0)).unwrap();
        assert_eq!(timeout, 2000);
        let other = Connection::open(&path).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        let key = ObservedHostKey::from_key("example.org".into(), 22, "Ed25519".into(), b"key".to_vec());
        let error = store.pin_ssh_host_key(&key).unwrap_err();
        assert!(matches!(error.downcast_ref::<rusqlite::Error>(),
            Some(rusqlite::Error::SqliteFailure(code, _))
                if code.code == rusqlite::ErrorCode::DatabaseBusy || code.code == rusqlite::ErrorCode::DatabaseLocked));
        assert_eq!(store.check_ssh_host_key(&key).unwrap(), HostTrust::Unknown);
        let audits: i64 = store.db.lock().unwrap().query_row("SELECT COUNT(*) FROM audit_log", [], |row| row.get(0)).unwrap();
        assert_eq!(audits, 0);
        other.execute_batch("ROLLBACK").unwrap();
        assert_eq!(store.pin_ssh_host_key(&key).unwrap(), PinResult::Added);
        let audits: i64 = store.db.lock().unwrap().query_row("SELECT COUNT(*) FROM audit_log", [], |row| row.get(0)).unwrap();
        assert_eq!(audits, 1);
    }
}

#[cfg(test)]
mod chat_storage_tests {
    use super::*;
    use sha2::{Digest,Sha256};

    #[test]
    fn persistent_context_owner_and_revision_isolation() {
        let cfg = Arc::new(Config {
            bind: "127.0.0.1:0".parse().unwrap(), access_key: String::new(),
            allowed_origins: vec![], database_path: ":memory:".into(),
            rbac_accounts: Some(crate::config::parse_rbac_accounts(&serde_json::json!([
                {"id":"alice","role":"admin","token":"A".repeat(40)},
                {"id":"bob","role":"operator","token":"B".repeat(40)}
            ]).to_string()).unwrap()),
        });
        let store = Arc::new(Store::in_memory().unwrap());
        let lease = |key: &str| {
            let hash: [u8;32] = Sha256::digest(key.repeat(40).as_bytes()).into();
            let principal = crate::auth::principal_for_digest_live(&hash, &cfg, &store).unwrap();
            ApiLease::new(cfg.clone(), store.clone(), &principal, hash, Role::Operator)
        };
        let alice = lease("A");
        let bob = lease("B");
        let (rev, _) = store.prepare_chat(&alice, "same", "first").unwrap();
        let (concurrent, _) = store.prepare_chat(&alice, "same", "other").unwrap();
        assert_eq!(rev, concurrent);
        assert!(store.record_chat(&alice,"same",&rev,"first".into(),"answer".into()).unwrap());
        assert!(!store.record_chat(&alice,"same",&concurrent,"other".into(),"stale".into()).unwrap());
        assert_eq!(store.list_chat(&alice).unwrap()[0].title, "first");
        assert_eq!(store.rename_chat(&alice,"same","first","Manual title").unwrap(), Some(true));
        assert_eq!(store.rename_chat(&alice,"same","first","Stale title").unwrap(), Some(false));
        assert_eq!(store.rename_chat(&bob,"same","first","Foreign title").unwrap(), None);
        assert_eq!(store.list_chat(&alice).unwrap()[0].title, "Manual title");
        let (rev, messages) = store.prepare_chat(&alice,"same","next").unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[1].content, "answer");
        assert_eq!(store.prepare_chat(&bob,"same","next").unwrap().1.len(),1);
        store.delete_chat(&bob,"same").unwrap();
        assert_eq!(store.prepare_chat(&alice,"same","next").unwrap().1.len(),3);
        store.delete_chat(&alice,"same").unwrap();
        assert!(!store.record_chat(&alice,"same",&rev,"next".into(),"stale".into()).unwrap());
        let (new, _) = store.prepare_chat(&alice,"same","new").unwrap();
        assert_ne!(new, rev);
        assert!(!store.record_chat(&alice,"same",&rev,"next".into(),"stale".into()).unwrap());
        let (bob_rev, _) = store.prepare_chat(&bob,"same","next").unwrap();
        let changed: [u8;32] = Sha256::digest("C".repeat(40).as_bytes()).into();
        store.rotate_api_token(&cfg,"bob",changed).unwrap();
        assert!(store.record_chat(&bob,"same",&bob_rev,"next".into(),"answer".into()).unwrap_err().is::<StaleStorageAuthorization>());
        assert!(store.delete_chat(&bob,"same").unwrap_err().is::<StaleStorageAuthorization>());
    }
}
