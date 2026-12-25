//! Independent local command executor foundation, not a PTY input path.
//! Not a sandbox: commands run with the service account's OS permissions.
//! Do not expose this to a socket until descendant containment, cancellation
//! accounting and live authorization/target checks are integrated.
use crate::ai_approval::{ApprovalContext, ApprovalPolicy, ApprovedCommand, ExecutionScope};
use std::path::Path;
use tokio::sync::Semaphore;
use std::sync::Arc;

const MAX_CONCURRENT: usize = 2;
#[cfg(any(unix, windows))]
pub(crate) const MAX_PIPE_BYTES: usize = 32 * 1024;
#[cfg(any(unix, windows))]
const EXECUTION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Debug)]
pub struct LocalOutput {
    /// None means the child terminated without a numeric exit code.
    pub exit_code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Share one executor across the service when integrating it.
/// The supervisor owns its permit until cleanup, even when the caller cancels.
pub struct LocalExecutor {
    slots: Arc<Semaphore>,
}
impl Default for LocalExecutor {
    fn default() -> Self { Self { slots: Arc::new(Semaphore::new(MAX_CONCURRENT)) } }
}

impl LocalExecutor {
    /// Consume the exact grant. The caller must supply the server-selected
    /// working directory and a fresh authorization/target/policy preflight.
    /// No user-supplied shell executable, environment or stdin is accepted.
    pub async fn execute(
        &self, grant: ApprovedCommand, current: &ApprovalContext,
        policy: ApprovalPolicy, cwd: &Path, preflight: impl FnOnce() -> bool,
    ) -> Result<LocalOutput, &'static str> {
        self.start(grant, current, policy, cwd, preflight)?
            .await.map_err(|_| "Local execution supervisor unavailable")?
    }

    /// Start synchronously on the caller's stack after the last preflight.
    /// Dropping the receiver requests cancellation of the supervisor.
    pub(crate) fn start(
        &self, grant: ApprovedCommand, current: &ApprovalContext,
        policy: ApprovalPolicy, cwd: &Path, preflight: impl FnOnce() -> bool,
    ) -> Result<tokio::sync::oneshot::Receiver<Result<LocalOutput, &'static str>>, &'static str> {
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (&self.slots, grant, current, policy, cwd, preflight);
            Err("Independent local execution is not supported on this platform")
        }
        #[cfg(any(unix, windows))]
        {
            if !cwd.is_absolute() { return Err("Invalid local execution directory"); }
            let permit = self.slots.clone().try_acquire_owned().map_err(|_| "Local execution capacity reached")?;
            if !preflight() { return Err("Local execution authorization changed"); }
            let (context, proposal) = grant.into_parts(current, policy, std::time::Instant::now())?;
            if context.scope() != ExecutionScope::IndependentLocal {
                return Err("Independent local execution scope required");
            }
            // Spawn synchronously after the grant/preflight checks. No queued
            // detached worker may start a command after the caller disappears.
            #[cfg(unix)]
            let child = spawn_unix(proposal.command(), cwd)?;
            #[cfg(windows)]
            let child = crate::ai_windows_exec::spawn(proposal.command(), cwd)?;
            let (tx, rx) = tokio::sync::oneshot::channel();
            tokio::spawn(async move {
                let _permit = permit;
                #[cfg(unix)]
                supervise_unix(child, EXECUTION_TIMEOUT, tx).await;
                #[cfg(windows)]
                crate::ai_windows_exec::supervise(child, EXECUTION_TIMEOUT, tx).await;
            });
            Ok(rx)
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
pub(crate) struct GroupChild {
    child: tokio::process::Child,
    pgid: libc::pid_t,
    armed: bool,
}
#[cfg(unix)]
impl GroupChild {
    fn signal_group(&self) -> Result<(), &'static str> {
        signal_pinned_group(self.pgid)
    }
}
/// Only call with a known, unreaped process-group leader spawned by us.
#[cfg(unix)]
fn signal_pinned_group(pgid: libc::pid_t) -> Result<(), &'static str> {
    if pgid <= 1 { return Err("Invalid local process group"); }

        // SAFETY: pgid is the positive PID of our newly spawned group leader.
        // The leader is not reaped until after signaling; its PID cannot be
        // reused while it remains our unreaped child.
        let result = unsafe { libc::kill(-pgid, libc::SIGKILL) };
        if result == 0 { return Ok(()); }
        let errno = std::io::Error::last_os_error().raw_os_error();
        if errno == Some(libc::ESRCH) { return Ok(()); }
        // Darwin can report EPERM for a group containing only an exited,
        // unreaped leader. Do not treat EPERM itself as successful cleanup.
        #[cfg(target_os = "macos")]
        if errno == Some(libc::EPERM) && darwin_only_exited_leader(pgid) {
            return Ok(());
        }
        Err("Local process group cleanup failed")

}
/// XNU proc_listpids with PROC_PGRP_ONLY includes live and zombie PIDs.
/// A positive, exact single-PID result is required; zero, errors, other
/// members or truncation all fail closed. The leader stays unreaped.
#[cfg(target_os = "macos")]
fn darwin_only_exited_leader(pgid: libc::pid_t) -> bool {
    if pgid <= 1 || !matches!(poll_unreaped(pgid), Ok(true)) { return false; }
    const PROC_PGRP_ONLY: u32 = 2;
    let mut members = [0 as libc::pid_t; 2];
    // SAFETY: aligned writable PID storage; buffersize is in bytes.
    let bytes = unsafe { libc::proc_listpids(PROC_PGRP_ONLY, pgid as u32,
        members.as_mut_ptr().cast(), std::mem::size_of_val(&members) as libc::c_int) };
    bytes == std::mem::size_of::<libc::pid_t>() as libc::c_int && members[0] == pgid
        && matches!(poll_unreaped(pgid), Ok(true))
}

#[cfg(unix)]
impl Drop for GroupChild {
    fn drop(&mut self) {
        if self.armed { let _ = self.signal_group(); }
        // Tokio kill_on_drop is a direct-child fallback at runtime shutdown.
    }
}

#[cfg(unix)]
fn spawn_unix(command: &str, cwd: &Path) -> Result<GroupChild, &'static str> {
    use std::process::Stdio;
    let mut command_builder = tokio::process::Command::new("/bin/sh");
    command_builder.arg("-c").arg(command)
        .current_dir(cwd)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    spawn_group(command_builder).map_err(|_| "Cannot start independent local command")
}

#[cfg(unix)]
pub(crate) fn spawn_group(mut command_builder: tokio::process::Command) -> std::io::Result<GroupChild> {
    command_builder.kill_on_drop(true).process_group(0);
    let child = command_builder.spawn()?;
    let pgid = child.id().and_then(|id| libc::pid_t::try_from(id).ok())
        .filter(|id| *id > 1).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "Invalid local process group"))?;
    Ok(GroupChild { child, pgid, armed: true })
}

/// Query the OS synchronously. The native siginfo_t is not Send and must
/// never be retained across an async suspension point.
#[cfg(unix)]
pub(crate) fn poll_unreaped(pid: libc::pid_t) -> Result<bool, &'static str> {
    loop {
        // SAFETY: zeroed siginfo_t is writable output storage for waitid.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let result = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) };
        if result != 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) { continue; }
            return Err("Local command wait failed");
        }
        // SAFETY: successful waitid initializes siginfo; zero means no event.
        return Ok(unsafe { info.si_pid() } == pid);
    }
}

/// Observe termination without reaping the leader (WNOWAIT), so the group
/// remains pinned while output pipes drain and cleanup signals are sent.
#[cfg(unix)]
async fn wait_unreaped(pid: libc::pid_t) -> Result<(), &'static str> {
    loop {
        if poll_unreaped(pid)? { return Ok(()); }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// Linux /proc observation while the unreaped group leader pins the PGID.
/// Require that no other process-table entry remains in the group. This is
/// lifecycle evidence only; it does not claim filesystem/network isolation.
#[cfg(target_os = "linux")]
fn linux_only_exited_leader(pgid: libc::pid_t) -> bool {
    if pgid <= 1 || !matches!(poll_unreaped(pgid), Ok(true)) {
        return false;
    }
    let entries = match std::fs::read_dir("/proc") {
        Ok(entries) => entries,
        Err(_) => return false,
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => return false,
        };
        let pid = match entry.file_name().to_string_lossy().parse::<libc::pid_t>() {
            Ok(pid) if pid > 0 => pid,
            _ => continue,
        };
        if pid == pgid {
            continue;
        }
        let stat = match std::fs::read_to_string(entry.path().join("stat")) {
            Ok(stat) => stat,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return false,
        };
        // comm is parenthesized and may itself contain spaces or ')'.
        let Some((_, fields)) = stat.rsplit_once(')') else {
            return false;
        };
        let fields: Vec<_> = fields.split_whitespace().collect();
        // After comm: state, ppid, pgrp.
        if fields.len() < 3 {
            return false;
        }
        let process_group = match fields[2].parse::<libc::pid_t>() {
            Ok(group) => group,
            Err(_) => return false,
        };
        if process_group == pgid {
            return false;
        }
    }
    matches!(poll_unreaped(pgid), Ok(true))
}

#[cfg(unix)]
async fn cleanup_group(group: &GroupChild) -> Result<(), &'static str> {
    cleanup_pinned_group(group.pgid).await
}
/// Shared by the pipe and real PTY supervisors. Caller must retain the
/// unreaped, positively identified leader until this completes.
#[cfg(unix)]
pub(crate) async fn cleanup_pinned_group(pgid: libc::pid_t) -> Result<(), &'static str> {
    if pgid <= 1 { return Err("Invalid local process group"); }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        // Keep the leader unreaped so its PID/PGID cannot be recycled while
        // checking the group. Repeatedly kill and require two observations
        // that only the exited leader remains. Linux requires readable /proc;
        // macOS uses proc_listpids. Unknown states fail closed.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut alone = false;
        loop {
            let signalled = signal_pinned_group(pgid).is_ok();
            #[cfg(target_os = "macos")]
            let observed = signalled && darwin_only_exited_leader(pgid);
            #[cfg(target_os = "linux")]
            let observed = signalled && linux_only_exited_leader(pgid);
            if observed && alone { return Ok(()); }
            alone = observed;
            if tokio::time::Instant::now() >= deadline {
                return Err("Local process group cleanup could not be verified");
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    signal_pinned_group(pgid)

}

#[cfg(unix)]
async fn supervise_unix(group: GroupChild, deadline: std::time::Duration,
    tx: tokio::sync::oneshot::Sender<Result<LocalOutput, &'static str>>)
{
    supervise_group(group, deadline, tx, None).await;
}

#[cfg(unix)]
pub(crate) async fn supervise_group(group: GroupChild, deadline: std::time::Duration,
    tx: tokio::sync::oneshot::Sender<Result<LocalOutput, &'static str>>, input: Option<Vec<u8>>)
{
    supervise_group_with_cancel(group,deadline,tx,input,None).await;
}
/// Unlike dropping a receiver, an explicit cancel channel leaves the result
/// path available until verified same-group cleanup and child reaping.
#[cfg(unix)]
pub(crate) async fn supervise_group_with_cancel(mut group: GroupChild, deadline: std::time::Duration,
    mut tx: tokio::sync::oneshot::Sender<Result<LocalOutput, &'static str>>, input: Option<Vec<u8>>,
    mut cancel: Option<tokio::sync::oneshot::Receiver<()>>)
{
    let stdin = group.child.stdin.take();
    let result = match (group.child.stdout.take(), group.child.stderr.take()) {
        (Some(stdout), Some(stderr)) => {
            let work = async {
                let write_input = async {
                    use tokio::io::AsyncWriteExt;
                    if let Some(input) = input {
                        let mut pipe = stdin.ok_or("Local command input unavailable")?;
                        pipe.write_all(&input).await.map_err(|_| "Local command input failed")?;
                        pipe.shutdown().await.map_err(|_| "Local command input failed")?;
                    }
                    Ok::<_, &'static str>(())
                };
                let (_, stdout, stderr, _) = tokio::try_join!(wait_unreaped(group.pgid), capture(stdout), capture(stderr), write_input)?;
                Ok::<_, &'static str>((stdout, stderr))
            };
            tokio::select! {
                biased;
                _ = tx.closed() => Err("Local command cancelled"),
                _ = async { match &mut cancel { Some(rx) => { let _ = rx.await; }, None => std::future::pending::<()>().await } } => Err("Local command cancelled"),
                result = tokio::time::timeout(deadline, work) => match result {
                    Ok(result) => result,
                    Err(_) => Err("Local command timed out"),
                }
            }
        }
        _ => Err("Local command output unavailable"),
    };
    // Kill remaining same-group descendants even on successful shell exit.
    // Never signal a numeric group ID again once the leader has been reaped.
    let cleanup = cleanup_group(&group).await;
    group.armed = false;
    if cleanup.is_err() { let _ = group.child.start_kill(); }
    // Retain the capacity permit in the supervisor until actual direct-child
    // reaping. A stuck kernel task may retain a slot indefinitely: fail closed.
    let status = group.child.wait().await.map_err(|_| "Local command cleanup failed");
    let result = match (cleanup, status, result) {
        (Err(message), _, _) | (_, Err(message), _) => Err(message),
        (Ok(()), Ok(status), Ok((stdout, stderr))) =>
            Ok(LocalOutput { exit_code: status.code(), stdout, stderr }),
        (Ok(()), Ok(_), Err(message)) => Err(message),
    };
    let _ = tx.send(result);
}

/// Only the documented Codex initialize/initialized/model/list handshake.
#[cfg(unix)]
pub(crate) async fn supervise_codex_catalog(mut group:GroupChild,mut tx:tokio::sync::oneshot::Sender<Result<serde_json::Value,&'static str>>) {
    use tokio::io::{AsyncReadExt,AsyncWriteExt};
    use serde_json::json;
    let work=async {
        let mut input=group.child.stdin.take().ok_or("Catalog input unavailable")?;
        let mut output=tokio::io::BufReader::new(group.child.stdout.take().ok_or("Catalog output unavailable")?);
        async fn send(input:&mut tokio::process::ChildStdin,value:serde_json::Value)->Result<(),&'static str>{
            let text=format!("{}\n",value);
            input.write_all(text.as_bytes()).await.map_err(|_|"Catalog request failed")?;
            input.flush().await.map_err(|_|"Catalog request failed")
        }
        async fn receive(output:&mut tokio::io::BufReader<tokio::process::ChildStdout>,id:u64,used:&mut usize)->Result<serde_json::Value,&'static str>{
            let mut line=Vec::new();
            loop{
                let byte=output.read_u8().await.map_err(|_|"Catalog response unavailable")?;
                *used+=1;
                if *used>256*1024{return Err("Catalog output limit exceeded")}
                if byte==b'\n'{
                    let value:serde_json::Value=serde_json::from_slice(&line).map_err(|_|"Invalid catalog response")?;
                    line.clear();
                    if value["id"].as_u64()==Some(id){
                        if value.get("error").is_some(){return Err("Vendor catalog unavailable")}
                        return value.get("result").cloned().ok_or("Invalid catalog response");
                    }
                }else{line.push(byte)}
            }
        }
        let mut used=0;
        send(&mut input,json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"winkterm","title":"WinkTerm","version":"0.1.0"}}})).await?;
        receive(&mut output,1,&mut used).await?;
        send(&mut input,json!({"method":"initialized"})).await?;
        send(&mut input,json!({"id":2,"method":"model/list","params":{"limit":100}})).await?;
        receive(&mut output,2,&mut used).await
    };
    let result=tokio::select!{
        biased;
        _=tx.closed()=>Err("Catalog cancelled"),
        result=tokio::time::timeout(std::time::Duration::from_secs(15),work)=>result.unwrap_or(Err("Vendor catalog timed out")),
    };
    let cleanup=cleanup_group(&group).await;
    group.armed=false;
    if cleanup.is_err(){let _=group.child.start_kill();}
    let reaped=group.child.wait().await;
    let _=tx.send(if cleanup.is_err()||reaped.is_err(){Err("Catalog process cleanup failed")}else{result});
}

#[cfg(all(test, unix))]
async fn run_unix(command: &str, cwd: &Path, deadline: std::time::Duration)
    -> Result<LocalOutput, &'static str>
{
    let child = spawn_unix(command, cwd)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(supervise_unix(child, deadline, tx));
    rx.await.map_err(|_| "Local execution supervisor unavailable")?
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
            "fixture-terminal".into(), Uuid::new_v4()).unwrap().with_scope(ExecutionScope::IndependentLocal)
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
        let preview = ctx.clone().with_scope(ExecutionScope::PreviewOnly);
        assert!(matches!(executor.execute(grant(&preview,"printf nope"),&preview,ApprovalPolicy::Ask,&cwd,|| true).await,
            Err("Independent local execution scope required")));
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

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn darwin_cleanup_requires_exited_leader_without_other_members() {
        let cwd = std::env::temp_dir();
        let mut group = spawn_unix("exit 7", &cwd).unwrap();
        tokio::time::timeout(Duration::from_secs(5), wait_unreaped(group.pgid)).await.unwrap().unwrap();
        assert!(darwin_only_exited_leader(group.pgid));
        group.signal_group().unwrap();
        group.armed = false;
        assert_eq!(group.child.wait().await.unwrap().code(), Some(7));

        let mut group = spawn_unix("sleep 5 & wait", &cwd).unwrap();
        assert!(!darwin_only_exited_leader(group.pgid));
        group.signal_group().unwrap();
        group.armed = false;
        group.child.wait().await.unwrap();

        let mut group = spawn_unix("sleep 5 </dev/null >/dev/null 2>&1 & exit 0", &cwd).unwrap();
        tokio::time::timeout(Duration::from_secs(5), wait_unreaped(group.pgid)).await.unwrap().unwrap();
        assert!(!darwin_only_exited_leader(group.pgid));
        group.signal_group().unwrap();
        group.armed = false;
        group.child.wait().await.unwrap();
    }

    #[test]
    fn supervisor_future_is_send() {
        fn require_send<T: Send>(_: T) {}
        require_send(wait_unreaped(2));
        // The future is dropped without polling; no OS query is performed.
    }

    #[tokio::test]
    async fn same_group_background_child_cannot_write_after_cleanup() {
        let dir = std::env::temp_dir().join(format!("winkterm-group-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let command = "(sleep 1; printf late > marker) </dev/null >/dev/null 2>&1 & exit 0";
        let output = run_unix(command, &dir, Duration::from_secs(5)).await.unwrap();
        assert_eq!(output.exit_code, Some(0));
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(!dir.join("marker").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn cancellation_retains_capacity_until_supervisor_cleanup() {
        // Exercise both cancellation near the initial fork and cancellation
        // after the background shell has announced that it is running.
        // The marker is gated until after cleanup, so a slow CI scheduler
        // cannot let the fixture write before cancellation was requested.
        for (command, ready) in [
            ("printf ready > ready; (while [ ! -f release ]; do sleep 0.05; done; printf late > marker) & wait", "ready"),
            ("(printf ready > child-ready; while [ ! -f release ]; do sleep 0.05; done; printf late > marker) & wait", "child-ready"),
        ] {
            let dir = std::env::temp_dir().join(format!("winkterm-cancel-{}", Uuid::new_v4()));
            std::fs::create_dir(&dir).unwrap();
            let executor = Arc::new(LocalExecutor::default());
            let ctx = context();
            let cwd = dir.clone();
            let worker = executor.clone();
            let task = tokio::spawn(async move {
                worker.execute(grant(&ctx, command), &ctx, ApprovalPolicy::Ask, &cwd, || true).await
            });
            tokio::time::timeout(Duration::from_secs(5), async {
                while !dir.join(ready).exists() { tokio::time::sleep(Duration::from_millis(20)).await; }
            }).await.unwrap();
            assert_eq!(executor.slots.available_permits(), MAX_CONCURRENT - 1);
            task.abort();
            let _ = task.await;
            tokio::time::timeout(Duration::from_secs(5), async {
                while executor.slots.available_permits() != MAX_CONCURRENT {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }).await.unwrap();
            assert!(!dir.join("marker").exists());
            std::fs::write(dir.join("release"), b"release").unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert!(!dir.join("marker").exists(), "Background process survived cleanup ({ready})");
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[tokio::test]
    async fn direct_child_timeout_and_output_limit() {
        let cwd = std::env::temp_dir();
        let result = run_unix("exec /bin/sleep 5",&cwd,Duration::from_millis(100)).await;
        assert!(matches!(result,Err("Local command timed out")));
        let result = run_unix("exec head -c 32769 /dev/zero",&cwd,Duration::from_secs(5)).await;
        assert!(matches!(result,Err("Local command output limit exceeded")), "{result:?}");
        let result = run_unix("exec head -c 32769 /dev/zero >&2",&cwd,Duration::from_secs(5)).await;
        assert!(matches!(result,Err("Local command output limit exceeded")), "{result:?}");
        let output = run_unix("exec head -c 32768 /dev/zero",&cwd,Duration::from_secs(5)).await.unwrap();
        assert_eq!(output.stdout.len(),MAX_PIPE_BYTES);
        assert_eq!(output.exit_code,Some(0));
    }
}

#[cfg(any(unix,windows))]
#[path = "desktop_codex_rpc.rs"]
pub(crate) mod desktop_codex_rpc;
