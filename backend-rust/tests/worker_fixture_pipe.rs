//! Native lifecycle acceptance for the protocol-only Worker fixture.
//! The fixture launcher is test-only in purpose; no production route is enabled.
use std::{
    future::Future,
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::time::sleep;
use winkterm_rust::worker_budget::{BudgetFault, OutputBudget, RunDeadlines};
use winkterm_rust::worker_native::{start_fixture, FixtureMode};
use winkterm_rust::worker_pipe::{read_fixture_pipes, FixturePipeSummary, PipeFault};
use winkterm_rust::worker_protocol::ProtocolError;

const NORMAL_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug)]
enum Outcome {
    PipesClosed(FixturePipeSummary),
    PipeFailed(PipeFault),
    SupervisorFailed,
    CancelRequested,
    ExitDeadline,
}

#[derive(Debug)]
struct Observation {
    outcome: Outcome,
    exit_code: Option<i32>,
    kill_requested: bool,
}

fn temp_root(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!("winkterm-worker-{label}-{}", uuid::Uuid::new_v4()))
}

async fn remove_root(path: &Path) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match std::fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(error)
                if cfg!(windows)
                    && matches!(error.raw_os_error(), Some(32) | Some(33))
                    && Instant::now() < deadline =>
            {
                // A terminated Windows process can release its current-directory
                // handle just after the process/job exit observation.
                sleep(Duration::from_millis(25)).await;
            }
            Err(error) => return Err(error),
        }
    }
}

async fn wait_for(path: &Path, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !path.exists() {
        assert!(Instant::now() < deadline, "fixture marker did not appear: {}", path.display());
        sleep(Duration::from_millis(10)).await;
    }
}

async fn run_fixture(
    mode: FixtureMode,
    supervisor_deadline: Duration,
    cancel: impl Future<Output = ()>,
) -> io::Result<Observation> {
    let root = temp_root("run");
    std::fs::create_dir(&root)?;
    let executable = PathBuf::from(env!("CARGO_BIN_EXE_worker-fixture"));
    let process = start_fixture(&executable, &root, mode, supervisor_deadline)
        .map_err(io::Error::other)?;
    let mut receiver = process.result;
    let mut supervisor = process.supervisor;
    tokio::pin!(cancel);

    let mut raw_result = None;
    let cancelled = tokio::select! {
        biased;
        _ = &mut cancel => true,
        result = &mut receiver => {
            raw_result = Some(result);
            false
        }
    };

    if cancelled {
        drop(receiver);
        tokio::time::timeout(Duration::from_secs(5), &mut supervisor)
            .await.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "native cleanup timeout"))?
            .map_err(|error| io::Error::other(error.to_string()))?;
        remove_root(&root).await?;
        return Ok(Observation { outcome: Outcome::CancelRequested, exit_code: None, kill_requested: true });
    }

    supervisor.await.map_err(|error| io::Error::other(error.to_string()))?;
    let result = raw_result.expect("selected result branch");
    let observed = match result {
        Ok(Ok(output)) => {
            let deadlines = RunDeadlines::new(
                Instant::now(), Duration::from_secs(10), Duration::from_secs(10), Duration::from_secs(20),
            ).expect("valid parser deadlines");
            let parsed = read_fixture_pipes(
                output.stdout.as_slice(),
                output.stderr.as_slice(),
                OutputBudget::new(4096, 4096, 8192).expect("valid output budget"),
                deadlines,
            ).await;
            let outcome = match parsed {
                Ok(summary) => Outcome::PipesClosed(summary),
                Err(fault) => Outcome::PipeFailed(fault),
            };
            Observation { outcome, exit_code: output.exit_code, kill_requested: false }
        }
        Ok(Err("Local command timed out")) => Observation {
            outcome: Outcome::ExitDeadline, exit_code: None, kill_requested: true,
        },
        Ok(Err("Local command cancelled")) => Observation {
            outcome: Outcome::CancelRequested, exit_code: None, kill_requested: true,
        },
        Ok(Err(_)) => Observation {
            outcome: Outcome::SupervisorFailed,
            exit_code: None, kill_requested: false,
        },
        Err(_) => Observation {
            outcome: Outcome::SupervisorFailed,
            exit_code: None, kill_requested: false,
        },
    };
    let _ = std::fs::remove_dir_all(&root);
    Ok(observed)
}

#[tokio::test]
async fn native_fixture_stdout_stderr_and_direct_exit_are_observed() {
    let observed = run_fixture(FixtureMode::Normal, NORMAL_TIMEOUT, std::future::pending()).await.unwrap();
    assert_eq!(observed.exit_code, Some(0));
    assert!(!observed.kill_requested);
    match observed.outcome {
        Outcome::PipesClosed(summary) => {
            assert!(summary.stdout_bytes > 0);
            assert_eq!(summary.stderr_bytes, 0);
        }
        other => panic!("unexpected fixture outcome: {other:?}"),
    }
}

#[tokio::test]
async fn early_exit_without_ready_is_reaped() {
    let observed = run_fixture(FixtureMode::ExitBeforeReady, NORMAL_TIMEOUT, std::future::pending()).await.unwrap();
    assert!(matches!(observed.outcome, Outcome::PipeFailed(PipeFault::MissingReady)));
    assert_eq!(observed.exit_code, Some(7));
}

#[tokio::test]
async fn successful_pipe_read_does_not_hide_nonzero_exit() {
    let observed = run_fixture(FixtureMode::ExitAfterReady, NORMAL_TIMEOUT, std::future::pending()).await.unwrap();
    assert!(matches!(observed.outcome, Outcome::PipesClosed(_)));
    assert_eq!(observed.exit_code, Some(7));
    assert!(!observed.kill_requested);
}

#[tokio::test]
async fn malformed_frame_is_reaped() {
    let observed = run_fixture(FixtureMode::TruncatedFrame, NORMAL_TIMEOUT, std::future::pending()).await.unwrap();
    assert!(matches!(observed.outcome, Outcome::PipeFailed(PipeFault::Protocol(ProtocolError::TruncatedFrame))));
    assert_eq!(observed.exit_code, Some(0));
}

#[tokio::test]
async fn stderr_overflow_is_reaped() {
    let observed = run_fixture(FixtureMode::StderrOverflow, NORMAL_TIMEOUT, std::future::pending()).await.unwrap();
    assert!(matches!(observed.outcome, Outcome::PipeFailed(PipeFault::Budget(BudgetFault::OutputLimit))));
}

#[tokio::test]
async fn stalled_fixture_is_terminated_and_reaped() {
    let observed = run_fixture(FixtureMode::StallAfterReady, Duration::from_millis(500), std::future::pending()).await.unwrap();
    assert!(matches!(observed.outcome, Outcome::ExitDeadline));
    assert!(observed.kill_requested);
}

#[tokio::test]
async fn cancellation_terminates_native_fixture() {
    let root = temp_root("cancel");
    std::fs::create_dir(&root).unwrap();
    let executable = PathBuf::from(env!("CARGO_BIN_EXE_worker-fixture"));
    let process = start_fixture(&executable, &root, FixtureMode::StallAfterReady, NORMAL_TIMEOUT).unwrap();
    wait_for(&root.join("ready"), Duration::from_secs(3)).await;
    drop(process.result);
    tokio::time::timeout(Duration::from_secs(5), process.supervisor)
        .await.unwrap().unwrap();
    remove_root(&root).await.unwrap();
}

#[tokio::test]
async fn native_group_or_job_terminates_descendant_after_parent_exit() {
    let root = temp_root("descendant");
    std::fs::create_dir(&root).unwrap();
    let executable = PathBuf::from(env!("CARGO_BIN_EXE_worker-fixture"));
    let process = start_fixture(&executable, &root, FixtureMode::SpawnDescendant, NORMAL_TIMEOUT).unwrap();
    let output = process.result.await.unwrap().unwrap();
    process.supervisor.await.unwrap();
    assert_eq!(output.exit_code, Some(0));
    assert!(root.join("descendant-ready").is_file());
    std::fs::write(root.join("release"), b"release").unwrap();
    sleep(Duration::from_millis(500)).await;
    assert!(!root.join("marker").exists(), "descendant ran after native cleanup completed");
    std::fs::remove_dir_all(root).unwrap();
}
