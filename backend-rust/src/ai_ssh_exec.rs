//! Bounded standalone SSH exec on an authenticated, host-key-verified
//! transport. No PTY, no credentials retained, no automatic retry/reconnect.
//! Cancellation abandons the transport; the remote OS may continue the
//! command. Do not interpret channel close as remote process termination.
use crate::{ai_approval::{CommandProposal, ApprovalContext, ApprovedCommand},
    ssh_terminal::RemoteTerminal, terminal::InputCheck};
use std::sync::Arc;
use tokio::sync::{Semaphore, oneshot};
use ssh2::{Channel, ErrorCode, Session};
use std::{io::{ErrorKind, Read}, thread, time::{Duration, Instant}};

const MAX_PIPE_BYTES: usize = 32 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(12);

/// Shared admission boundary; permits travel with the queued actor work
/// and cannot be released merely by dropping the requesting socket.
pub(crate) struct SshExecutor {
    slots: Arc<Semaphore>,
}

impl Default for SshExecutor {
    fn default() -> Self { Self { slots: Arc::new(Semaphore::new(2)) } }
}

impl SshExecutor {
    pub(crate) fn start(&self, terminal: &RemoteTerminal, grant: ApprovedCommand,
        context: ApprovalContext, check: InputCheck)
        -> Result<oneshot::Receiver<Result<SshOutput, &'static str>>, &'static str>
    {
        let permit = self.slots.clone().try_acquire_owned().map_err(|_| "SSH execution capacity reached")?;
        terminal.queue_exec(grant, context, check, permit)
    }
}

#[derive(Debug)]
pub struct SshOutput {
    /// libssh2 reports zero if the server omits an exit status.
    /// A reported exit signal is represented by None.
    pub exit_code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

struct Guard<F> {
    deadline: Instant,
    check: F,
}
impl<F: Fn() -> bool> Guard<F> {
    fn check(&self) -> Result<(), &'static str> {
        if ! (self.check)() { return Err("SSH command authorization changed or cancelled"); }
        if Instant::now() >= self.deadline { return Err("SSH command timed out"); }
        Ok(())
    }

    /// Retry only EAGAIN with the same request and same channel. No other
    /// libssh2 operations are interleaved with a pending request.
    fn retry<T>(&self, mut operation: impl FnMut() -> Result<T, ssh2::Error>,
        message: &'static str) -> Result<T, &'static str>
    {
        loop {
            self.check()?;
            match operation() {
                Ok(value) => return Ok(value),
                Err(error) if error.code() == ErrorCode::Session(-37) => thread::sleep(POLL),
                Err(_) => return Err(message),
            }
        }
    }
}

fn drain(reader: &mut impl Read, output: &mut Vec<u8>) -> Result<usize, &'static str> {
    let mut buffer = [0u8; 4096];
    match reader.read(&mut buffer) {
        Ok(n) => {
            if n > MAX_PIPE_BYTES.saturating_sub(output.len()) {
                return Err("SSH command output limit exceeded");
            }
            output.extend_from_slice(&buffer[..n]);
            Ok(n)
        }
        Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(0),
        Err(error) if error.kind() == ErrorKind::Interrupted => Ok(0),
        Err(_) => Err("SSH command output unavailable"),
    }
}

fn collect(channel: &mut Channel, guard: &Guard<impl Fn() -> bool>)
    -> Result<(Vec<u8>, Vec<u8>), &'static str>
{
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    loop {
        guard.check()?;
        let out = drain(channel, &mut stdout)?;
        guard.check()?;
        let err = drain(&mut channel.stderr(), &mut stderr)?;
        // libssh2 EOF is false while unread channel data remains. Drain
        // both streams before acknowledging completion.
        if out == 0 && err == 0 && channel.eof() { return Ok((stdout, stderr)); }
        if out == 0 && err == 0 { thread::sleep(POLL); }
    }
}

/// Only the owning thread may use this session, and no other channels may
/// be serviced concurrently by this standalone primitive. On *any* error
/// the caller must abandon the transport, not resume a partial request.
/// The public VerifiedSshSession wrapper enforces ownership by consumption.
pub(crate) fn execute(session: &Session, proposal: &CommandProposal,
    check: impl Fn() -> bool) -> Result<SshOutput, &'static str>
{
    execute_with_timeout(session, proposal, check, TIMEOUT)
}

fn execute_with_timeout(session: &Session, proposal: &CommandProposal,
    check: impl Fn() -> bool, timeout: Duration) -> Result<SshOutput, &'static str>
{
    let guard = Guard { deadline: Instant::now() + timeout, check };
    guard.check()?;
    if !session.authenticated() { return Err("SSH authentication required"); }
    session.set_blocking(false);
    let mut channel = guard.retry(|| session.channel_session(), "SSH exec channel unavailable")?;
    // No PTY, no environment requests and no stdin payload. Do not send the
    // approved command twice on a separate channel if any request fails.
    guard.retry(|| channel.exec(proposal.command()), "SSH command start failed")?;
    guard.retry(|| channel.send_eof(), "SSH command stdin close failed")?;
    let (stdout, stderr) = collect(&mut channel, &guard)?;
    guard.retry(|| channel.close(), "SSH command channel close failed")?;
    guard.retry(|| channel.wait_close(), "SSH command channel close unconfirmed")?;
    let signal = guard.retry(|| channel.exit_signal(), "SSH command exit signal unavailable")?;
    let exit_code = if signal.exit_signal.is_some() { None } else {
        Some(guard.retry(|| channel.exit_status(), "SSH command exit status unavailable")?)
    };
    guard.check()?;
    Ok(SshOutput { exit_code, stdout, stderr })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, io::Cursor};

    #[test]
    fn output_limit_is_exact() {
        let mut output = Vec::new();
        let mut data = Cursor::new(vec![7; MAX_PIPE_BYTES + 1]);
        while output.len() < MAX_PIPE_BYTES {
            assert!(drain(&mut data, &mut output).unwrap() > 0);
        }
        assert_eq!(output.len(), MAX_PIPE_BYTES);
        assert_eq!(drain(&mut data, &mut output), Err("SSH command output limit exceeded"));
        assert_eq!(output.len(), MAX_PIPE_BYTES);
    }

    #[test]
    fn pending_requests_recheck_cancellation_and_deadline() {
        let attempts = Cell::new(0);
        let guard = Guard { deadline: Instant::now() + Duration::from_secs(1),
            check: || attempts.get() < 2 };
        let result: Result<(), _> = guard.retry(|| {
            attempts.set(attempts.get() + 1);
            Err(ssh2::Error::from_errno(ErrorCode::Session(-37)))
        }, "fixture");
        assert_eq!(result, Err("SSH command authorization changed or cancelled"));
        assert_eq!(attempts.get(), 2);

        let guard = Guard { deadline: Instant::now(), check: || true };
        let result = guard.retry(|| -> Result<(), ssh2::Error> { panic!("expired request attempted") }, "fixture");
        assert_eq!(result, Err("SSH command timed out"));
    }
}
