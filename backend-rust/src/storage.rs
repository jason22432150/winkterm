use anyhow::{bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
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
             CREATE TABLE IF NOT EXISTS audit_log (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
               action TEXT NOT NULL,
               outcome TEXT NOT NULL
             );",
        )?;
        Ok(Self { db: Mutex::new(db) })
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
