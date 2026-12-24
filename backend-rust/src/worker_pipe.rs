//! Bounded asynchronous pipe reader for the protocol-only fixture.
//! No process launch, tool dispatch, or OS containment authority is provided.
use crate::worker_budget::{BudgetFault, OutputBudget, OutputStream, RunDeadlines};
use crate::worker_protocol::{
    parse_envelope, validate_worker_message, FrameDecoder, MessageKind, ProtocolError,
    SequenceGuard, MAX_READ_CHUNK_BYTES,
};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt};

#[derive(Debug, PartialEq, Eq)]
pub enum PipeFault {
    Budget(BudgetFault),
    Protocol(ProtocolError),
    ReadFailed,
    MissingReady,
    UnexpectedFixtureMessage,
}

impl From<BudgetFault> for PipeFault {
    fn from(value: BudgetFault) -> Self {
        Self::Budget(value)
    }
}

impl From<ProtocolError> for PipeFault {
    fn from(value: ProtocolError) -> Self {
        Self::Protocol(value)
    }
}

/// Successful EOF on both pipes is not proof of process exit or sandboxing.
#[derive(Debug, PartialEq, Eq)]
pub struct FixturePipeSummary {
    pub stdout_bytes: usize,
    pub stderr_bytes: usize,
}

/// Read both streams concurrently without retaining stderr or forwarding raw
/// protocol data. Only the known fixture's one ready event is accepted.
/// The caller owns the child and must terminate/reap it on every error.
/// Production handshake, result correlation and tool dispatch are separate.
pub async fn read_fixture_pipes<O, E>(
    mut stdout: O,
    mut stderr: E,
    mut budget: OutputBudget,
    mut deadlines: RunDeadlines,
) -> Result<FixturePipeSummary, PipeFault>
where
    O: AsyncRead + Unpin,
    E: AsyncRead + Unpin,
{
    let mut out = vec![0u8; MAX_READ_CHUNK_BYTES];
    let mut err = vec![0u8; MAX_READ_CHUNK_BYTES];
    let mut decoder = FrameDecoder::new();
    let mut sequence = SequenceGuard::new();
    let mut ready = false;
    let mut out_eof = false;
    let mut err_eof = false;
    let mut summary = FixturePipeSummary {
        stdout_bytes: 0,
        stderr_bytes: 0,
    };
    // Periodic checks also run when neither pipe is producing bytes.
    // Check each read as well, so a flood cannot starve deadline checks.
    let mut tick = tokio::time::interval(Duration::from_millis(10));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    while !out_eof || !err_eof {
        deadlines.check(Instant::now())?;
        tokio::select! {
            result = stdout.read(&mut out), if !out_eof => {
                deadlines.check(Instant::now())?;
                let n = result.map_err(|_| PipeFault::ReadFailed)?;
                if n == 0 {
                    decoder.finish()?;
                    if !ready {
                        return Err(PipeFault::MissingReady);
                    }
                    out_eof = true;
                } else {
                    budget.charge(OutputStream::Stdout, n)?;
                    summary.stdout_bytes += n;
                    for frame in decoder.feed(&out[..n])? {
                        let message = parse_envelope(&frame, "fixture-run")?;
                        validate_worker_message(&message)?;
                        sequence.accept(message.sequence)?;
                        let payload = &message.payload;
                        if ready || message.kind != MessageKind::Event
                            || payload.get("event").and_then(serde_json::Value::as_str) != Some("worker.ready")
                            || !payload.get("capabilities").and_then(serde_json::Value::as_array).is_some_and(Vec::is_empty)
                            || !payload.get("worker_version").and_then(serde_json::Value::as_str)
                                .is_some_and(|v| !v.is_empty() && v.len() <= 128 && v.is_ascii())
                        {
                            return Err(PipeFault::UnexpectedFixtureMessage);
                        }
                        deadlines.mark_ready(Instant::now())?;
                        ready = true;
                    }
                }
            }
            result = stderr.read(&mut err), if !err_eof => {
                deadlines.check(Instant::now())?;
                let n = result.map_err(|_| PipeFault::ReadFailed)?;
                if n == 0 {
                    err_eof = true;
                } else {
                    budget.charge(OutputStream::Stderr, n)?;
                    summary.stderr_bytes += n;
                }
            }
            _ = tick.tick() => {}
        }
    }
    deadlines.check(Instant::now())?;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_protocol::encode_frame;

    fn ready_frame() -> Vec<u8> {
        encode_frame(br#"{"protocol":"winkterm.agent-worker","version":1,"kind":"event","message_id":"ready","run_id":"fixture-run","sequence":1,"sent_at":"1970-01-01T00:00:00Z","payload":{"event":"worker.ready","capabilities":[],"worker_version":"fixture"}}"#).unwrap()
    }

    fn limits() -> RunDeadlines {
        RunDeadlines::new(Instant::now(), Duration::from_secs(5), Duration::from_secs(5), Duration::from_secs(10)).unwrap()
    }

    #[tokio::test]
    async fn accepts_ready_and_drains_both_streams() {
        let frame = ready_frame();
        let result = read_fixture_pipes(frame.as_slice(), b"diagnostic".as_slice(), OutputBudget::new(4096, 4096, 8192).unwrap(), limits()).await.unwrap();
        assert_eq!(result, FixturePipeSummary { stdout_bytes: frame.len(), stderr_bytes: 10 });
    }

    #[tokio::test]
    async fn rejects_missing_ready_and_partial_eof() {
        let budget = || OutputBudget::new(4096, 4096, 8192).unwrap();
        assert_eq!(read_fixture_pipes(tokio::io::empty(), tokio::io::empty(), budget(), limits()).await, Err(PipeFault::MissingReady));
        assert_eq!(read_fixture_pipes(&[0u8, 0][..], tokio::io::empty(), budget(), limits()).await, Err(PipeFault::Protocol(ProtocolError::TruncatedFrame)));
    }

    #[tokio::test]
    async fn rejects_duplicate_ready() {
        let mut bytes = ready_frame();
        bytes.extend(ready_frame());
        let result = read_fixture_pipes(bytes.as_slice(), tokio::io::empty(), OutputBudget::new(4096, 4096, 8192).unwrap(), limits()).await;
        assert!(matches!(result, Err(PipeFault::Protocol(ProtocolError::SequenceMismatch { .. }))));
    }

    #[tokio::test]
    async fn rejects_output_over_budget() {
        let frame = ready_frame();
        let result = read_fixture_pipes(frame.as_slice(), b"flood".as_slice(), OutputBudget::new(4096, 4, 8192).unwrap(), limits()).await;
        assert_eq!(result, Err(PipeFault::Budget(BudgetFault::OutputLimit)));
    }

    #[tokio::test]
    async fn stalled_pipe_has_startup_deadline() {
        let (_writer, reader) = tokio::io::duplex(64);
        let deadlines = RunDeadlines::new(Instant::now(), Duration::from_millis(30), Duration::from_secs(1), Duration::from_secs(3)).unwrap();
        let result = tokio::time::timeout(Duration::from_secs(5), read_fixture_pipes(reader, tokio::io::empty(), OutputBudget::new(4096, 4096, 8192).unwrap(), deadlines)).await.unwrap();
        assert!(matches!(result, Err(PipeFault::Budget(BudgetFault::StartupDeadline | BudgetFault::RunDeadline))));
    }
}
