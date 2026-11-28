use anyhow::{bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use crate::ssh::{HostTrust, ObservedHostKey, PinResult};
use std::{path::Path, sync::Mutex};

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
            "chat" | "craft" | "terminal" | "reviewer"
        ) {
            bail!("Unsupported AI task mode");
        }
        if !matches!(
            self.provider.as_str(),
            "openai" | "anthropic" | "ollama" | "codex" | "custom"
        ) {
            bail!("Unsupported provider");
        }
        if self.model.trim().is_empty() || self.model.len() > 160 {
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

pub struct Store {
    db: Mutex<Connection>,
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
               created_at_secs INTEGER NOT NULL CHECK(created_at_secs > 0)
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
        Ok(Self { db: Mutex::new(db) })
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
                state.total_bytes as i64, state.expected_sha256,
                state.offset as i64, state.created_at_secs as i64,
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
             WHERE id=?2 AND offset=?3 AND total_bytes>=?1",
            params![new as i64, id, old as i64],
        )?;
        if updated != 1 {
            bail!("Upload checkpoint was changed or removed");
        }
        Ok(())
    }

    pub fn remove_upload_checkpoint(&self, id: &str) -> Result<()> {
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        db.execute("DELETE FROM sftp_upload_checkpoints WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn list_upload_checkpoints(&self) -> Result<Vec<UploadCheckpoint>> {
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let mut stmt = db.prepare(
            "SELECT id,owner_id,host,port,username,relative_path,remote_stage_name,
                    total_bytes,expected_sha256,offset,created_at_secs
             FROM sftp_upload_checkpoints ORDER BY created_at_secs,id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(UploadCheckpoint {
                id: row.get(0)?,
                owner_id: row.get(1)?,
                host: row.get(2)?,
                port: row.get(3)?,
                username: row.get(4)?,
                relative_path: row.get(5)?,
                remote_stage_name: row.get(6)?,
                total_bytes: row.get(7)?,
                expected_sha256: row.get(8)?,
                offset: row.get(9)?,
                created_at_secs: row.get(10)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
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
        route.validate()?;
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.unchecked_transaction()?;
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
        let db = self.db.lock().map_err(|_| anyhow::anyhow!("Database lock poisoned"))?;
        let tx = db.unchecked_transaction()?;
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
