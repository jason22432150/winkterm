//! Run only the Cargo-built, non-privileged fixture; not an OS sandbox test.
use std::process::Stdio;
use std::time::{Duration, Instant};
use winkterm_rust::worker_budget::{OutputBudget, RunDeadlines};
use winkterm_rust::worker_pipe::read_fixture_pipes;

#[tokio::test]
async fn actual_fixture_stdout_and_stderr_close() {
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_worker-fixture"))
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let result = read_fixture_pipes(
        stdout,
        stderr,
        OutputBudget::new(4096, 4096, 8192).unwrap(),
        RunDeadlines::new(Instant::now(), Duration::from_secs(10), Duration::from_secs(10), Duration::from_secs(20)).unwrap(),
    ).await;
    if result.is_err() {
        let _ = child.kill().await;
    }
    let status = match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
        Ok(status) => status.unwrap(),
        Err(_) => {
            child.kill().await.unwrap();
            panic!("fixture exit deadline exceeded");
        }
    };
    let summary = result.unwrap();
    assert!(status.success());
    assert!(summary.stdout_bytes > 0);
    assert_eq!(summary.stderr_bytes, 0);
}
