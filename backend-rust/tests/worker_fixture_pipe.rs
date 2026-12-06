//! Lifecycle acceptance for the Cargo-built protocol fixture only.
//! This does not grant production launch or prove descendant containment.
use std::future::{pending, Future};
use std::io;
use std::process::{ExitStatus, Stdio};
use std::time::{Duration, Instant};
use tokio::process::{Child, Command};
use winkterm_rust::worker_budget::{BudgetFault, OutputBudget, RunDeadlines};
use winkterm_rust::worker_pipe::{read_fixture_pipes, FixturePipeSummary, PipeFault};
use winkterm_rust::worker_protocol::ProtocolError;

const CLEANUP_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug)]
enum Outcome {
    PipesClosed(FixturePipeSummary),
    PipeFailed(PipeFault),
    CancelRequested,
    ExitDeadline,
}

#[derive(Debug)]
struct Observation {
    outcome: Outcome,
    status: ExitStatus,
    kill_requested: bool,
}

/// Explicitly wait for the direct child. An unsuccessful cleanup is an error,
/// not a fabricated exit observation. kill_on_drop is only a last resort.
async fn terminate_and_wait(child: &mut Child) -> io::Result<(ExitStatus, bool)> {
    if let Some(status) = child.try_wait()? {
        return Ok((status, false));
    }
    if let Err(error) = child.start_kill() {
        // A process may exit between try_wait and start_kill.
        if let Some(status) = child.try_wait()? {
            return Ok((status, false));
        }
        return Err(error);
    }
    let status = tokio::time::timeout(CLEANUP_TIMEOUT, child.wait())
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "fixture reaping unconfirmed"))??;
    Ok((status, true))
}

async fn run_fixture(
    mode: &str,
    idle: Duration,
    cancel: impl Future<Output = ()>,
) -> io::Result<Observation> {
    // No caller-supplied executable or inherited credential environment.
    let mut child = Command::new(env!("CARGO_BIN_EXE_worker-fixture"))
        .arg(mode)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let budget = OutputBudget::new(4096, 4096, 8192).expect("valid fixture budget");
    let deadlines = RunDeadlines::new(
        Instant::now(),
        Duration::from_secs(10),
        idle,
        Duration::from_secs(20),
    ).expect("valid fixture deadlines");

    // The read future owns both pipes. Cancellation drops that future and
    // closes its handles before the direct child is explicitly reaped.
    tokio::pin!(cancel);
    let outcome = tokio::select! {
        biased;
        _ = &mut cancel => Outcome::CancelRequested,
        result = read_fixture_pipes(stdout, stderr, budget, deadlines) => match result {
            Ok(summary) => Outcome::PipesClosed(summary),
            Err(fault) => Outcome::PipeFailed(fault),
        },
    };

    // EOF alone is not process exit. A separate bounded wait checks status.
    // Keep cancellation active even after both pipe handles close.
    let outcome = match outcome {
        Outcome::PipesClosed(summary) => {
            tokio::select! {
                biased;
                _ = &mut cancel => Outcome::CancelRequested,
                result = tokio::time::timeout(CLEANUP_TIMEOUT, child.wait()) => {
                    match result {
                        Ok(Ok(status)) => return Ok(Observation {
                            outcome: Outcome::PipesClosed(summary),
                            status,
                            kill_requested: false,
                        }),
                        Ok(Err(error)) => {
                            terminate_and_wait(&mut child).await?;
                            return Err(error);
                        }
                        Err(_) => Outcome::ExitDeadline,
                    }
                }
            }
        }
        other => other,
    };
    let (status, kill_requested) = terminate_and_wait(&mut child).await?;
    Ok(Observation { outcome, status, kill_requested })
}

const NORMAL_IDLE: Duration = Duration::from_secs(10);

#[tokio::test]
async fn actual_fixture_stdout_and_stderr_close() {
    let observed = run_fixture("normal", NORMAL_IDLE, pending()).await.unwrap();
    assert!(observed.status.success());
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
    let observed = run_fixture("exit-before-ready", NORMAL_IDLE, pending()).await.unwrap();
    assert!(matches!(observed.outcome, Outcome::PipeFailed(PipeFault::MissingReady)));
    assert!(!observed.status.success());
}

#[tokio::test]
async fn successful_pipe_read_does_not_hide_nonzero_exit() {
    let observed = run_fixture("exit-after-ready", NORMAL_IDLE, pending()).await.unwrap();
    assert!(matches!(observed.outcome, Outcome::PipesClosed(_)));
    assert_eq!(observed.status.code(), Some(7));
    assert!(!observed.kill_requested);
}

#[tokio::test]
async fn malformed_frame_is_reaped() {
    let observed = run_fixture("truncated-frame", NORMAL_IDLE, pending()).await.unwrap();
    assert!(matches!(observed.outcome, Outcome::PipeFailed(PipeFault::Protocol(ProtocolError::TruncatedFrame))));
    // A normal exit may race with cleanup. The returned status, not the
    // kill flag, is the direct-child exit observation.
    assert!(observed.status.success() || observed.kill_requested);
}

#[tokio::test]
async fn stderr_overflow_is_reaped() {
    let observed = run_fixture("stderr-overflow", NORMAL_IDLE, pending()).await.unwrap();
    assert!(matches!(observed.outcome, Outcome::PipeFailed(PipeFault::Budget(BudgetFault::OutputLimit))));
}

#[tokio::test]
async fn stalled_fixture_is_terminated_and_reaped() {
    let observed = run_fixture("stall-after-ready", Duration::from_millis(500), pending()).await.unwrap();
    assert!(matches!(observed.outcome, Outcome::PipeFailed(PipeFault::Budget(BudgetFault::IdleDeadline))));
    assert!(observed.kill_requested);
    assert!(!observed.status.success());
}

#[tokio::test]
async fn cancellation_terminates_and_reaps_fixture() {
    let observed = run_fixture("stall-after-ready", NORMAL_IDLE, async {}).await.unwrap();
    assert!(matches!(observed.outcome, Outcome::CancelRequested));
    assert!(observed.kill_requested);
    assert!(!observed.status.success());
}
