//! Process-level tests of the built server and the actual maintenance CLI.
//! Every invocation uses a unique disposable directory and fixture keys.
use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::mpsc,
    time::Duration,
};
use winkterm_rust::{
    ssh::{SshCredential, SshTarget},
    storage::Store,
    vault::{CredentialInfo, VaultKey},
};
use zeroize::Zeroizing;

struct Fixture {
    dir: PathBuf,
    db: PathBuf,
    old: PathBuf,
    new: PathBuf,
    info: CredentialInfo,
}

impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("winkterm-cli-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let db = dir.join("vault.sqlite3");
        let old = dir.join("old.key");
        let new = dir.join("new.key");
        for (path, value) in [(&old, [11u8;32]), (&new, [22u8;32])] {
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options.open(path).unwrap().write_all(&value).unwrap();
        }
        let info = CredentialInfo {
            id: uuid::Uuid::new_v4().to_string(), owner_id: "alice".into(),
            label: "CLI fixture".into(), host: "example.org".into(),
            port: 22, username: "remote".into(), auth_type: "password".into(),
        };
        {
            let store = Store::open(&db).unwrap();
            store.enable_vault(VaultKey::from_bytes([11;32])).unwrap();
            store.save_ssh_credential(&info, &SshCredential::Password(
                Zeroizing::new("disposable CLI password".into())
            )).unwrap();
        }
        Self { dir, db, old, new, info }
    }

    fn command(&self, key: &Path) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_winkterm-rust"));
        // Remove inherited key-source settings (including CI native stores).
        // Retain the OS environment needed for the executable and loader.
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("WINKTERM_") {
                cmd.env_remove(name);
            }
        }
        cmd.env("WINKTERM_DB_PATH", &self.db)
            .env("WINKTERM_VAULT_KEY_FILE", key)
            .env("WINKTERM_VAULT_NEW_KEY_FILE", &self.new)
            .env("RUST_LOG", "winkterm_rust=info")
            .stdin(Stdio::null());
        cmd
    }

    fn cli(&self, key: &Path, args: &[&str]) -> Output {
        self.command(key).args(args).output().unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.dir); }
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
}

fn start_server(fixture: &Fixture) -> Server {
    let mut child = Server(fixture.command(&fixture.old)
        .env("WINKTERM_BIND", "127.0.0.1:0")
        .env("WINKTERM_RBAC_USERS_JSON", serde_json::json!([
            {"id":"alice","role":"admin","token":"a".repeat(40)}
        ]).to_string())
        .stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap());
    let stdout = child.0.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if line.contains("Rust migration service listening") {
                let _ = tx.send(());
            }
        }
    });
    rx.recv_timeout(Duration::from_secs(20)).expect("Fixture server did not bind");
    child
}

fn ok(output: Output, expected: &str) {
    assert!(output.status.success(), "CLI unexpectedly failed: {}", String::from_utf8_lossy(&output.stderr));
    assert!(String::from_utf8_lossy(&output.stdout).contains(expected), "Expected CLI success message");
}

fn denied(output: Output, expected: &str) {
    assert!(!output.status.success(), "CLI unexpectedly succeeded");
    assert!(String::from_utf8_lossy(&output.stderr).contains(expected),
        "Expected failure category: {expected}, got {}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn cli_rotates_only_when_server_is_offline_and_preserves_key_files() {
    let fixture = Fixture::new();
    ok(fixture.cli(&fixture.old, &["vault-verify"]), "Vault verification succeeded: 1");
    denied(fixture.cli(&fixture.old, &["vault-rotate"]), "Usage:");
    let mut server = start_server(&fixture);
    denied(fixture.cli(&fixture.old, &["vault-verify"]), "Database is in use");
    denied(fixture.cli(&fixture.old, &["vault-rotate", "--confirm-offline"]), "Database is in use");
    // A separate server also cannot use the same database, even with a
    // different listener port. All invocations use this disposable fixture.
    let second = fixture.command(&fixture.old)
        .env("WINKTERM_BIND", "127.0.0.1:0")
        .env("WINKTERM_RBAC_USERS_JSON", serde_json::json!([
            {"id":"alice","role":"admin","token":"b".repeat(40)}
        ]).to_string()).output().unwrap();
    denied(second, "Database is in use");
    server.0.kill().unwrap();
    assert!(!server.0.wait().unwrap().success());
    drop(server);
    ok(fixture.cli(&fixture.old, &["vault-verify"]), "Vault verification succeeded: 1");
    denied(fixture.cli(&fixture.new, &["vault-verify"]), "Vault verification failed");
    ok(fixture.cli(&fixture.old, &["vault-rotate", "--confirm-offline"]), "Vault rotation committed: 1");
    denied(fixture.cli(&fixture.old, &["vault-verify"]), "Vault verification failed");
    ok(fixture.cli(&fixture.new, &["vault-verify"]), "Vault verification succeeded: 1");
    assert_eq!(fs::read(&fixture.old).unwrap(), vec![11u8;32]);
    assert_eq!(fs::read(&fixture.new).unwrap(), vec![22u8;32]);
    let store = Store::open(&fixture.db).unwrap();
    store.enable_vault(VaultKey::from_bytes([22;32])).unwrap();
    let target = SshTarget { host: "example.org".into(), port: 22 };
    match store.load_ssh_credential("alice", &fixture.info.id, &target, "remote").unwrap().unwrap() {
        SshCredential::Password(value) => assert_eq!(value.as_str(), "disposable CLI password"),
        _ => panic!("Credential type changed"),
    }
}

#[test]
fn backup_and_restore_are_verified_and_never_overwrite() {
    let fixture = Fixture::new();
    let backup = fixture.dir.join("backup.sqlite3");
    let restored = fixture.dir.join("restored.sqlite3");
    let backup_path = backup.to_str().unwrap();
    let restored_path = restored.to_str().unwrap();
    // Preserve non-vault application records in the same consistent snapshot.
    let db = rusqlite::Connection::open(&fixture.db).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
        INSERT INTO audit_log(action,outcome) VALUES ('fixture.snapshot','success');").unwrap();
    // The fixture connection stays open to keep committed WAL data present.
    // It performs no concurrent writes while the offline command runs.
    denied(fixture.cli(&fixture.new, &["vault-backup", "--output", backup_path]), "Vault verification failed");
    assert!(!backup.exists());
    ok(fixture.cli(&fixture.old, &["vault-backup", "--output", backup_path]), "Vault backup created: 1");
    drop(db);
    let original_backup = fs::read(&backup).unwrap();
    denied(fixture.cli(&fixture.old, &["vault-backup", "--output", backup_path]), "refusing overwrite");
    assert_eq!(original_backup, fs::read(&backup).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&backup).unwrap().permissions().mode() & 0o077, 0);
    }
    let mut verify = fixture.command(&fixture.old);
    ok(verify.env("WINKTERM_DB_PATH", &backup).arg("vault-verify").output().unwrap(),
        "Vault verification succeeded: 1");
    let restore = |key: &Path, destination: &str| {
        fixture.command(key).env("WINKTERM_DB_PATH", &backup)
            .args(["vault-restore", "--output", destination, "--confirm-offline"])
            .output().unwrap()
    };
    denied(restore(&fixture.new, restored_path), "Vault verification failed");
    assert!(!restored.exists());
    let stale = fixture.dir.join("restored.sqlite3-wal");
    fs::write(&stale, b"existing sidecar").unwrap();
    denied(restore(&fixture.old, restored_path), "refusing overwrite");
    assert_eq!(fs::read(&stale).unwrap(), b"existing sidecar");
    fs::remove_file(stale).unwrap();
    ok(restore(&fixture.old, restored_path), "Vault restored to new database: 1");
    denied(restore(&fixture.old, restored_path), "refusing overwrite");
    {
        let store = Store::open(&restored).unwrap();
        store.enable_vault(VaultKey::from_bytes([11;32])).unwrap();
        let target = SshTarget { host: "example.org".into(), port: 22 };
        match store.load_ssh_credential("alice", &fixture.info.id, &target, "remote").unwrap().unwrap() {
            SshCredential::Password(value) => assert_eq!(value.as_str(), "disposable CLI password"),
            _ => panic!("Credential type changed"),
        }
    }
    let recovered = rusqlite::Connection::open(&restored).unwrap();
    let audit: i64 = recovered.query_row(
        "SELECT COUNT(*) FROM audit_log WHERE action='fixture.snapshot'", [], |row| row.get(0)
    ).unwrap();
    assert_eq!(audit, 1);
    drop(recovered);
    assert_eq!(original_backup, fs::read(&backup).unwrap());
    let corrupt = fixture.dir.join("corrupt.sqlite3");
    fs::write(&corrupt, b"not a database").unwrap();
    let rejected = fixture.dir.join("rejected.sqlite3");
    let result = fixture.command(&fixture.old).env("WINKTERM_DB_PATH", &corrupt)
        .args(["vault-restore", "--output", rejected.to_str().unwrap(), "--confirm-offline"])
        .output().unwrap();
    assert!(!result.status.success());
    assert!(!rejected.exists());
    let incompatible = fixture.dir.join("incompatible.sqlite3");
    fs::copy(&backup, &incompatible).unwrap();
    rusqlite::Connection::open(&incompatible).unwrap()
        .execute("UPDATE schema_meta SET version=999", []).unwrap();
    let result = fixture.command(&fixture.old).env("WINKTERM_DB_PATH", &incompatible)
        .args(["vault-restore", "--output", rejected.to_str().unwrap(), "--confirm-offline"])
        .output().unwrap();
    denied(result, "Unsupported WinkTerm backup schema version");
    assert!(!rejected.exists());
}
