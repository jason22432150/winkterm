//! Process-level tests of the built server and the actual maintenance CLI.
//! Every invocation uses a unique disposable directory and fixture keys.
use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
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
        #[cfg(windows)]
        {
            let output = Command::new(env!("CARGO_BIN_EXE_winkterm-rust"))
                .args(["vault-init-private-dir", "--output"]).arg(&dir).output().unwrap();
            assert!(output.status.success(), "Private fixture directory failed: {}", String::from_utf8_lossy(&output.stderr));
        }
        #[cfg(not(windows))]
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

// A startup regression must not hang the entire cross-platform test job.
fn bounded_startup_failure(mut command: Command) -> Output {
    let mut child = Server(command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if child.0.try_wait().unwrap().is_some() {
            // Child has exited; drain the small startup output.
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            use std::io::Read;
            child.0.stdout.take().unwrap().read_to_end(&mut stdout).unwrap();
            child.0.stderr.take().unwrap().read_to_end(&mut stderr).unwrap();
            return Output { status: child.0.wait().unwrap(), stdout, stderr };
        }
        assert!(Instant::now() < deadline, "Server unexpectedly remained running");
        std::thread::sleep(Duration::from_millis(25));
    }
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

#[test]
fn encrypted_backup_authenticates_full_snapshot_and_requires_both_keys() {
    let fixture = Fixture::new();
    let archive = fixture.dir.join("backup.wkb");
    let second = fixture.dir.join("second.wkb");
    let restored = fixture.dir.join("restored-encrypted.sqlite3");
    let archive_path = archive.to_str().unwrap();
    let restored_path = restored.to_str().unwrap();
    let cmd = |source: &Path, master: &Path, backup_key: &Path, args: &[&str]| {
        fixture.command(master).env("WINKTERM_DB_PATH", source)
            .env("WINKTERM_VAULT_BACKUP_KEY_FILE", backup_key)
            .args(args).output().unwrap()
    };
    denied(fixture.cli(&fixture.old, &["vault-backup-encrypted", "--output", archive_path]),
        "Configure a dedicated backup key source");
    denied(cmd(&fixture.db, &fixture.old, &fixture.old, &["vault-backup-encrypted", "--output", archive_path]),
        "Backup key must differ");
    assert!(!archive.exists());
    ok(cmd(&fixture.db, &fixture.old, &fixture.new, &["vault-backup-encrypted", "--output", archive_path]),
        "Encrypted vault backup created: 1");
    ok(cmd(&fixture.db, &fixture.old, &fixture.new, &["vault-backup-encrypted", "--output", second.to_str().unwrap()]),
        "Encrypted vault backup created: 1");
    let bytes = fs::read(&archive).unwrap();
    assert_eq!(&bytes[..8], b"WINKBK01");
    assert_ne!(&bytes[16..28], &fs::read(&second).unwrap()[16..28]);
    for plaintext in [b"SQLite format 3".as_slice(), b"example.org", b"CLI fixture"] {
        assert!(!bytes.windows(plaintext.len()).any(|w| w == plaintext));
    }
    denied(cmd(&fixture.db, &fixture.old, &fixture.new, &["vault-backup-encrypted", "--output", archive_path]),
        "refusing overwrite");
    ok(cmd(&archive, &fixture.old, &fixture.new, &["vault-verify-encrypted"]),
        "Encrypted vault verification succeeded: 1");
    // Use a third key to distinguish authentication errors from same-key rejection.
    let wrong = fixture.dir.join("wrong.key");
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&wrong).unwrap().write_all(&[33u8;32]).unwrap();
    denied(cmd(&archive, &fixture.old, &wrong, &["vault-verify-encrypted"]), "Backup archive authentication failed");
    denied(cmd(&archive, &wrong, &fixture.new, &["vault-restore-encrypted", "--output", restored_path, "--confirm-offline"]),
        "Vault verification failed");
    assert!(!restored.exists());
    let corrupt = fixture.dir.join("tampered.wkb");
    for index in [0, 8, 16, 28, bytes.len()-1] {
        let mut damaged = bytes.clone();
        damaged[index] ^= 1;
        fs::write(&corrupt, damaged).unwrap();
        let result = cmd(&corrupt, &fixture.old, &fixture.new,
            &["vault-restore-encrypted", "--output", restored_path, "--confirm-offline"]);
        assert!(!result.status.success());
        assert!(!restored.exists());
    }
    for damaged in [&bytes[..bytes.len()-1], &bytes[..10]] {
        fs::write(&corrupt, damaged).unwrap();
        assert!(!cmd(&corrupt, &fixture.old, &fixture.new, &["vault-verify-encrypted"]).status.success());
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    fs::write(&corrupt, trailing).unwrap();
    denied(cmd(&corrupt, &fixture.old, &fixture.new, &["vault-verify-encrypted"]), "length mismatch");
    ok(cmd(&archive, &fixture.old, &fixture.new, &["vault-restore-encrypted", "--output", restored_path, "--confirm-offline"]),
        "Encrypted vault restored to new database: 1");
    denied(cmd(&archive, &fixture.old, &fixture.new, &["vault-restore-encrypted", "--output", restored_path, "--confirm-offline"]),
        "refusing overwrite");
    let store = Store::open(&restored).unwrap();
    store.enable_vault(VaultKey::from_bytes([11;32])).unwrap();
    assert_eq!(store.list_ssh_credentials("alice").unwrap().len(), 1);
    assert_eq!(fs::read(&archive).unwrap(), bytes);
    assert_eq!(fs::read(&fixture.old).unwrap(), vec![11u8;32]);
    assert_eq!(fs::read(&fixture.new).unwrap(), vec![22u8;32]);
}

#[test]
fn restore_is_quarantined_until_explicit_recovery_resets_stale_authorization() {
    use sha2::{Digest, Sha256};
    let fixture = Fixture::new();
    let backup = fixture.dir.join("old.wkb");
    let restored = fixture.dir.join("recovery.sqlite3");
    let db = rusqlite::Connection::open(&fixture.db).unwrap();
    let stale = "s".repeat(40);
    let digest = Sha256::digest(stale.as_bytes());
    db.execute("INSERT INTO api_token_overrides(user_id,token_sha256,revoked) VALUES ('old-admin',?1,0)", [&digest[..]]).unwrap();
    db.execute("INSERT INTO ssh_host_keys(host,port,algorithm,public_key,fingerprint_sha256) VALUES ('example.org',22,'ssh-ed25519',X'01','fixture')", []).unwrap();
    db.execute("INSERT INTO sftp_upload_checkpoints(id,owner_id,host,port,username,relative_path,remote_stage_name,total_bytes,expected_sha256,offset,created_at_secs)
        VALUES ('fixture','upload-owner','example.org',22,'remote','x','stage',1,'fixture',0,1)", []).unwrap();
    drop(db);
    let encrypted = |source: &Path, args: &[&str]| fixture.command(&fixture.old)
        .env("WINKTERM_DB_PATH", source).env("WINKTERM_VAULT_BACKUP_KEY_FILE", &fixture.new)
        .args(args).output().unwrap();
    ok(encrypted(&fixture.db, &["vault-backup-encrypted", "--output", backup.to_str().unwrap()]), "Encrypted vault backup created");
    ok(encrypted(&backup, &["vault-restore-encrypted", "--output", restored.to_str().unwrap(), "--confirm-offline"]), "recovery quarantined");
    let source_bytes = fs::read(&backup).unwrap();
    let config = |id: &str, token: &str| serde_json::json!([
        {"id":id,"role":"admin","token":token}
    ]).to_string();
    {
        let store = Store::open(&restored).unwrap();
        assert!(store.ensure_recovery_ready().is_err());
    }
    // The actual server must reject before opening a network listener.
    let mut rejected_command = fixture.command(&fixture.old);
    rejected_command.env("WINKTERM_DB_PATH", &restored)
        .env("WINKTERM_BIND", "127.0.0.1:0")
        .env("WINKTERM_RBAC_USERS_JSON", config("old-admin", &stale));
    let rejected = bounded_startup_failure(rejected_command);
    denied(rejected, "Restored database is quarantined");
    let activate = |id: &str, token: &str| fixture.command(&fixture.old)
        .env("WINKTERM_DB_PATH", &restored)
        .env("WINKTERM_RBAC_USERS_JSON", config(id, token))
        .args(["vault-recovery-activate", "--confirm-fresh-admin-reset-trust"]).output().unwrap();
    denied(activate("alice", &"f".repeat(40)), "already present in the snapshot");
    denied(activate("recovery-admin", &stale), "already present in the snapshot");
    let fresh = "f".repeat(40);
    ok(activate("recovery-admin", &fresh), "Vault recovery activated");
    denied(activate("other-admin", &"g".repeat(40)), "pending restored database");
    let store = Store::open(&restored).unwrap();
    store.ensure_recovery_ready().unwrap();
    store.enable_vault(VaultKey::from_bytes([11;32])).unwrap();
    assert_eq!(store.list_ssh_credentials("alice").unwrap().len(), 1);
    let overrides = store.list_api_token_overrides().unwrap();
    for id in ["alice", "old-admin", "upload-owner"] {
        let item = overrides.iter().find(|o| o.user_id == id).unwrap();
        assert!(item.revoked && item.token_hash.is_none());
    }
    let recovery = overrides.iter().find(|o| o.user_id == "recovery-admin").unwrap();
    assert!(!recovery.revoked);
    assert_eq!(recovery.token_hash.unwrap().as_slice(), Sha256::digest(fresh.as_bytes()).as_slice());

    use winkterm_rust::{auth::principal_for_key_live, config::{Config, parse_rbac_accounts}};
    let unknown = "u".repeat(40);
    let stale_configured = "z".repeat(40);
    let mut cfg = Config {
        bind: "127.0.0.1:0".parse().unwrap(), access_key: String::new(),
        allowed_origins: vec![], database_path: restored.clone(),
        rbac_accounts: Some(parse_rbac_accounts(&serde_json::json!([
            {"id":"recovery-admin","role":"admin","token":stale_configured},
            {"id":"unknown-admin","role":"admin","token":unknown},
            {"id":"old-admin","role":"admin","token":stale}
        ]).to_string()).unwrap()),
    };
    store.ensure_recovery_authorization(&cfg).unwrap();
    assert_eq!(principal_for_key_live(&fresh, &cfg, &store).unwrap().id, "recovery-admin");
    for invalid in [&unknown, &stale, &stale_configured] {
        assert!(principal_for_key_live(invalid, &cfg, &store).is_none());
    }
    assert!(store.list_api_accounts(&cfg).unwrap().iter().find(|a| a.user_id == "unknown-admin").unwrap().revoked);
    assert!(store.revoke_api_token(&cfg, "recovery-admin").is_err(), "Inactive configured admin cannot satisfy last-admin protection");
    let new_token = "n".repeat(40);
    store.rotate_api_token(&cfg, "unknown-admin", Sha256::digest(new_token.as_bytes()).into()).unwrap();
    assert_eq!(principal_for_key_live(&new_token, &cfg, &store).unwrap().id, "unknown-admin");
    assert!(principal_for_key_live(&unknown, &cfg, &store).is_none());
    store.revoke_api_token(&cfg, "unknown-admin").unwrap();
    assert!(principal_for_key_live(&new_token, &cfg, &store).is_none());
    cfg.access_key = "legacy-recovery-fixture-key".into();
    assert!(store.ensure_recovery_authorization(&cfg).is_err());
    assert!(principal_for_key_live(&fresh, &cfg, &store).is_none());
    cfg.rbac_accounts = None;
    assert!(principal_for_key_live(&cfg.access_key, &cfg, &store).is_none());
    drop(store);

    // Exercise the real server bootstrap, including a configuration with
    // no known active administrator, a missing vault key and legacy mode.
    let mut no_admin = fixture.command(&fixture.old);
    no_admin.env("WINKTERM_DB_PATH", &restored).env("WINKTERM_BIND", "127.0.0.1:0")
        .env("WINKTERM_RBAC_USERS_JSON", config("never-in-snapshot", &unknown));
    denied(bounded_startup_failure(no_admin), "explicitly activated administrator");
    let mut no_key = fixture.command(&fixture.old);
    no_key.env("WINKTERM_DB_PATH", &restored).env("WINKTERM_BIND", "127.0.0.1:0")
        .env("WINKTERM_RBAC_USERS_JSON", config("recovery-admin", &fresh))
        .env_remove("WINKTERM_VAULT_KEY_FILE");
    denied(bounded_startup_failure(no_key), "requires the vault master key");
    let mut legacy = fixture.command(&fixture.old);
    legacy.env("WINKTERM_DB_PATH", &restored).env("WINKTERM_BIND", "127.0.0.1:0")
        .env("WINKTERM_WEB_ACCESS_KEY", "legacy-recovery-fixture-key")
        .env_remove("WINKTERM_VAULT_KEY_FILE");
    denied(bounded_startup_failure(legacy), "requires RBAC");
    let db = rusqlite::Connection::open(&restored).unwrap();
    for table in ["ssh_host_keys", "sftp_upload_checkpoints"] {
        let count: i64 = db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0)).unwrap();
        assert_eq!(count, 0);
    }
    assert_eq!(fs::read(&backup).unwrap(), source_bytes);
}
