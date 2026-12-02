//! Independent local command executor foundation, not a PTY input path.
//! Not a sandbox: commands run with the service account's OS permissions.
//! Do not expose this to a socket until descendant containment, cancellation
//! accounting and live authorization/target checks are integrated.
use crate::ai_approval::{ApprovalContext, ApprovalPolicy, ApprovedCommand};
use std::path::Path;
use tokio::sync::Semaphore;

const MAX_CONCURRENT: usize = 2;
#[cfg(unix)]
const MAX_PIPE_BYTES: usize = 32 * 1024;
#[cfg(unix)]
const EXECUTION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

pub struct LocalOutput {
    /// None means the child terminated without a numeric exit code.
    pub exit_code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Share one executor across the service when integrating it.
/// The semaphore limits active execution futures, not escaped descendants.
pub struct LocalExecutor {
    slots: Semaphore,
}
impl Default for LocalExecutor {
    fn default() -> Self { Self { slots: Semaphore::new(MAX_CONCURRENT) } }
}

impl LocalExecutor {
    /// Consume the exact grant. The caller must supply the server-selected
    /// working directory and a fresh authorization/target/policy preflight.
    /// No user-supplied shell executable, environment or stdin is accepted.
    pub async fn execute(
        &self, grant: ApprovedCommand, current: &ApprovalContext,
        policy: ApprovalPolicy, cwd: &Path, preflight: impl FnOnce() -> bool,
    ) -> Result<LocalOutput, &'static str> {
        #[cfg(not(unix))]
        {
            let _ = (&self.slots, grant, current, policy, cwd, preflight);
            Err("Independent local execution is not supported on this platform")
        }
        #[cfg(unix)]
        {
            if !cwd.is_absolute() { return Err("Invalid local execution directory"); }
            let _permit = self.slots.try_acquire().map_err(|_| "Local execution capacity reached")?;
            if !preflight() { return Err("Local execution authorization changed"); }
            let (_, proposal) = grant.into_parts(current, policy, std::time::Instant::now())?;
            run_unix(proposal.command(), cwd, EXECUTION_TIMEOUT).await
        }
    }
}

#[cfg(unix)]
async fn capture(mut pipe: impl tokio::io::AsyncRead + Unpin) -> Result<Vec<u8>, &'static str> {
    use tokio::io::AsyncReadExt;
    let mut result = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        let n = pipe.read(&mut buffer).await.map_err(|_| "Local command output unavailable")?;
        if n == 0 { return Ok(result); }
        if n > MAX_PIPE_BYTES.saturating_sub(result.len()) { return Err("Local command output limit exceeded"); }
        result.extend_from_slice(&buffer[..n]);
    }
}

#[cfg(unix)]
async fn reap_direct_child(child: &mut tokio::process::Child) -> Result<(), &'static str> {
    if matches!(child.try_wait(), Ok(Some(_))) { return Ok(()); }
    child.start_kill().map_err(|_| "Local command cleanup failed")?;
    tokio::time::timeout(std::time::Duration::from_secs(2), child.wait()).await
        .map_err(|_| "Local command cleanup timed out")?
        .map_err(|_| "Local command cleanup failed")?;
    Ok(())
}

#[cfg(unix)]
async fn run_unix(command: &str, cwd: &Path, deadline: std::time::Duration)
    -> Result<LocalOutput, &'static str>
{
    use std::process::Stdio;
    let mut child = tokio::process::Command::new("/bin/sh")
        .arg("-c").arg(command)
        .current_dir(cwd)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn().map_err(|_| "Cannot start independent local command")?;

    let result = match (child.stdout.take(), child.stderr.take()) {
        (Some(stdout), Some(stderr)) => {
            let work = async {
                let (status, stdout, stderr) = tokio::try_join!(
                    async { child.wait().await.map_err(|_| "Local command wait failed") },
                    capture(stdout),
                    capture(stderr),
                )?;
                Ok(LocalOutput { exit_code: status.code(), stdout, stderr })
            };
            match tokio::time::timeout(deadline, work).await {
                Ok(result) => result,
                Err(_) => Err("Local command timed out"),
            }
        }
        _ => Err("Local command output unavailable"),
    };
    if result.is_err() { reap_direct_child(&mut child).await?; }
    result
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::ai_approval::{ApprovalSlot, CommandProposal};
    use serde_json::json;
    use std::time::{Duration, Instant};
    use uuid::Uuid;

    fn context() -> ApprovalContext {
        ApprovalContext::new("admin".into(), "local-test".into(), Uuid::new_v4(),
            "fixture-terminal".into(), Uuid::new_v4()).unwrap()
    }
    fn grant(context: &ApprovalContext, command: &str) -> ApprovedCommand {
        let proposal = CommandProposal::parse(&json!({"tool":"terminal_exec","command":command}).to_string()).unwrap();
        let mut slot = ApprovalSlot::default();
        let now = Instant::now();
        let id = slot.propose(ApprovalPolicy::Ask, context.clone(), proposal, now).unwrap().approval_id;
        slot.decide(id, context, true, ApprovalPolicy::Ask, now).unwrap().unwrap()
    }

    #[tokio::test]
    async fn approved_shell_reports_actual_exit_and_separate_output() {
        let ctx = context();
        let executor = LocalExecutor::default();
        let output = executor.execute(grant(&ctx, "printf hello; printf error >&2; exit 7"),
            &ctx, ApprovalPolicy::Ask, &std::env::temp_dir(), || true).await.unwrap();
        assert_eq!(output.exit_code, Some(7));
        assert_eq!(output.stdout, b"hello");
        assert_eq!(output.stderr, b"error");
    }

    #[tokio::test]
    async fn independent_shell_has_null_stdin_and_fixed_environment() {
        let ctx = context();
        let executor = LocalExecutor::default();
        let command = r#"printf '%s|%s|%s' "$PATH" "${WINKTERM_WEB_ACCESS_KEY-unset}" "${SSH_AUTH_SOCK-unset}"; if read -r line; then exit 9; fi"#;
        let output = executor.execute(grant(&ctx, command), &ctx, ApprovalPolicy::Ask,
            &std::env::temp_dir(), || true).await.unwrap();
        assert_eq!(output.exit_code, Some(0));
        assert_eq!(output.stdout, b"/usr/bin:/bin:/usr/sbin:/sbin|unset|unset");
        assert!(output.stderr.is_empty());
    }

    #[tokio::test]
    async fn mismatched_context_policy_preflight_and_capacity_fail_closed() {
        let ctx = context();
        let other = context();
        let executor = LocalExecutor::default();
        let cwd = std::env::temp_dir();
        assert!(matches!(executor.execute(grant(&ctx,"printf nope"),&other,ApprovalPolicy::Ask,&cwd,|| true).await,
            Err("Tool authorization no longer valid")));
        assert!(matches!(executor.execute(grant(&ctx,"printf nope"),&ctx,ApprovalPolicy::ReadOnly,&cwd,|| true).await,
            Err("Tool authorization no longer valid")));
        assert!(matches!(executor.execute(grant(&ctx,"printf nope"),&ctx,ApprovalPolicy::Ask,&cwd,|| false).await,
            Err("Local execution authorization changed")));
        assert!(matches!(executor.execute(grant(&ctx,"printf nope"),&ctx,ApprovalPolicy::Ask,Path::new("."),|| true).await,
            Err("Invalid local execution directory")));
        let _held = executor.slots.try_acquire_many(MAX_CONCURRENT as u32).unwrap();
        assert!(matches!(executor.execute(grant(&ctx,"printf nope"),&ctx,ApprovalPolicy::Ask,&cwd,|| true).await,
            Err("Local execution capacity reached")));
    }

    #[tokio::test]
    async fn direct_child_timeout_and_output_limit() {
        let cwd = std::env::temp_dir();
        let result = run_unix("exec /bin/sleep 5",&cwd,Duration::from_millis(100)).await;
        assert!(matches!(result,Err("Local command timed out")));
        let result = run_unix("exec head -c 32769 /dev/zero",&cwd,Duration::from_secs(5)).await;
        assert!(matches!(result,Err("Local command output limit exceeded")));
        let result = run_unix("exec head -c 32769 /dev/zero >&2",&cwd,Duration::from_secs(5)).await;
        assert!(matches!(result,Err("Local command output limit exceeded")));
        let output = run_unix("exec head -c 32768 /dev/zero",&cwd,Duration::from_secs(5)).await.unwrap();
        assert_eq!(output.stdout.len(),MAX_PIPE_BYTES);
        assert_eq!(output.exit_code,Some(0));
    }
}
