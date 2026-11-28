//! Integration test for a deliberately isolated OpenSSH fixture on loopback.
//! Disabled unless the CI job opts in.
use std::{env, path::Path, sync::Arc, time::Duration};
use winkterm_rust::{
    ssh::{probe_host, require_trusted_host, HostTrust, PinResult, SshCredential, SshTarget, VerifiedSshSession},
    ssh_terminal::RemoteTerminal,
    storage::Store,
};
use zeroize::Zeroizing;

#[tokio::test]
async fn verified_openssh_shell_and_sftp_work() {
    if env::var("WINKTERM_SSH_E2E").ok().as_deref() != Some("1") {
        return;
    }
    let password = env::var("WINKTERM_SSH_E2E_PASSWORD").expect("SSH E2E fixture password missing");
    let expected = env::var("WINKTERM_SSH_E2E_FINGERPRINT").expect("SSH E2E expected fingerprint missing");
    let target = SshTarget { host: "127.0.0.1".into(), port: 23222 };
    let store = Arc::new(Store::in_memory().unwrap());

    let observed = probe_host(target.clone()).unwrap();
    assert_eq!(observed.fingerprint_sha256, expected);
    assert_eq!(store.check_ssh_host_key(&observed).unwrap(), HostTrust::Unknown);
    assert!(VerifiedSshSession::connect(target.clone(), &store).is_err());
    assert!(require_trusted_host(&store, &observed).is_err());
    assert_eq!(store.pin_ssh_host_key(&observed).unwrap(), PinResult::Added);

    let verify_store = store.clone();
    let verify_target = target.clone();
    let sftp_password = Zeroizing::new(password.clone());
    tokio::task::spawn_blocking(move || {
        let ssh = VerifiedSshSession::connect(verify_target, &verify_store).unwrap();
        ssh.authenticate_password("winktermtest", &sftp_password).unwrap();
        ssh.open_sftp().unwrap().stat(Path::new("/home/winktermtest")).unwrap();
    }).await.unwrap();

    // Authenticate using a disposable PEM kept only in process memory.
    let private_path = env::var("WINKTERM_SSH_E2E_CLIENT_KEY").expect("CI client key fixture missing");
    let private_pem = std::fs::read_to_string(private_path).unwrap();
    let key_target = target.clone();
    let key_store = store.clone();
    tokio::task::spawn_blocking(move || {
        let ssh = VerifiedSshSession::connect(key_target, &key_store).unwrap();
        let key = SshCredential::PrivateKey {
            pem: Zeroizing::new(private_pem), passphrase: None,
        };
        ssh.authenticate("winktermtest", &key).unwrap();
        ssh.open_sftp().unwrap().stat(Path::new("/home/winktermtest")).unwrap();
    }).await.unwrap();

    // Bounded listing must stay in the authenticated account's home and
    // reject a symlink that points outside that home.
    let list_store = store.clone();
    let list_target = target.clone();
    let list_pass = Zeroizing::new(password.clone());
    tokio::task::spawn_blocking(move || {
        let listing = winkterm_rust::sftp::list_directory(
            list_target.clone(), "winktermtest".into(),
            SshCredential::Password(list_pass), ".".into(), &list_store,
        ).unwrap();
        assert!(listing.entries.iter().any(|entry| entry.name == "ci-test-file.txt"));
        let escaped = winkterm_rust::sftp::list_directory(
            list_target, "winktermtest".into(),
            SshCredential::Password(Zeroizing::new("winkterm-ci-password".into())),
            "escape-external".into(), &list_store,
        );
        assert!(escaped.is_err(), "SFTP symlink escaped the account's home");
    }).await.unwrap();


    // End-to-end bounded download and upload, with duplicate-file refusal.
    let transfer_target = target.clone();
    let transfer_store = store.clone();
    tokio::task::spawn_blocking(move || {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use sha2::{Digest, Sha256};
        let received = winkterm_rust::sftp::download_file(
            transfer_target.clone(), "winktermtest".into(),
            SshCredential::Password(Zeroizing::new("winkterm-ci-password".into())),
            "ci-test-file.txt".into(), &transfer_store,
        ).unwrap();
        assert_eq!(STANDARD.decode(&received.data_base64).unwrap(), b"hello from CI\n");
        let bytes = b"Rust SFTP upload test\n";
        let checksum = format!("{:x}", Sha256::digest(bytes));
        let remote_name = format!("ci-upload-{}.txt", uuid::Uuid::new_v4());
        let send = || winkterm_rust::sftp::upload_file(
            transfer_target.clone(), "winktermtest".into(),
            SshCredential::Password(Zeroizing::new("winkterm-ci-password".into())),
            remote_name.clone(), STANDARD.encode(bytes), checksum.clone(), &transfer_store,
        );
        assert!(send().is_ok(), "First exclusive upload failed");
        assert!(send().is_err(), "Existing file was overwritten");
        let downloaded = winkterm_rust::sftp::download_file(
            transfer_target.clone(), "winktermtest".into(),
            SshCredential::Password(Zeroizing::new("winkterm-ci-password".into())),
            remote_name, &transfer_store,
        ).unwrap();
        assert_eq!(STANDARD.decode(&downloaded.data_base64).unwrap(), bytes);
        assert_eq!(downloaded.sha256, checksum);
        assert!(winkterm_rust::sftp::download_file(
            transfer_target, "winktermtest".into(),
            SshCredential::Password(Zeroizing::new("winkterm-ci-password".into())),
            "escape-external/passwd".into(), &transfer_store,
        ).is_err());
    }).await.unwrap();

    let worker = tokio::task::spawn_blocking(move || {
        RemoteTerminal::connect(
            target,
            "winktermtest".to_owned(),
            Zeroizing::new(password),
            "ci-connection".to_owned(),
            80, 24, store,
        )
    }).await.unwrap().unwrap();

    assert!(worker.is_alive());
    let mut events = worker.subscribe();
    worker.resize(100, 32).unwrap();
    worker.write(b"printf '%s\\n' $((6*7))\r").unwrap();

    let output = tokio::time::timeout(Duration::from_secs(15), async {
        let mut text = String::new();
        loop {
            let bytes = events.recv().await.expect("SSH actor output closed");
            text.push_str(&String::from_utf8_lossy(&bytes));
            if text.contains("42") {
                break text;
            }
            assert!(text.len() < 20000, "SSH output unbounded in test");
        }
    }).await.expect("Remote shell did not return expected output");
    assert!(output.contains("42"));

    worker.stop();
    tokio::time::timeout(Duration::from_secs(4), async {
        while worker.is_alive() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("SSH actor failed to stop");
}
