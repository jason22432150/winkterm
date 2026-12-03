//! Real loopback OpenSSH tests for exclusive actor dispatch.
//! No network targets or commands are supplied by the environment.
use crate::{
    ai_approval::{ApprovalContext, ApprovalPolicy, ApprovalSlot, ApprovedCommand, CommandProposal, ExecutionScope},
    ai_ssh_exec::SshExecutor, ssh::{probe_host, PinResult, SshTarget},
    ssh_terminal::RemoteTerminal, storage::Store, terminal::InputCheck,
};
use std::{env, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};
use zeroize::Zeroizing;

fn context(scope: ExecutionScope) -> ApprovalContext {
    ApprovalContext::new("fixture-owner".into(), "actor-fixture".into(), uuid::Uuid::new_v4(),
        "ssh-fixture".into(), uuid::Uuid::new_v4()).unwrap().with_scope(scope)
}

fn grant(ctx: &ApprovalContext, command: &str) -> ApprovedCommand {
    let proposal = CommandProposal::parse(&serde_json::json!({
        "tool":"terminal_exec","command":command
    }).to_string()).unwrap();
    let mut slot = ApprovalSlot::default();
    let now = Instant::now();
    let id = slot.propose(ApprovalPolicy::Ask, ctx.clone(), proposal, now).unwrap().approval_id;
    slot.decide(id, ctx, true, ApprovalPolicy::Ask, now).unwrap().unwrap()
}

#[tokio::test]
async fn verified_actor_exec_preserves_pty_or_closes_on_error() {
    if env::var("WINKTERM_SSH_E2E").ok().as_deref() != Some("1") { return; }
    let password = Zeroizing::new(env::var("WINKTERM_SSH_E2E_PASSWORD").expect("fixture password"));
    let store = Arc::new(Store::in_memory().unwrap());
    let target = SshTarget { host: "127.0.0.1".into(), port: 23222 };
    let observed = probe_host(target.clone()).unwrap();
    assert_eq!(observed.fingerprint_sha256, env::var("WINKTERM_SSH_E2E_FINGERPRINT").unwrap());
    assert_eq!(store.pin_ssh_host_key(&observed).unwrap(), PinResult::Added);
    let connect = |id: &str| {
        RemoteTerminal::connect(target.clone(), "winktermtest".into(), password.clone(),
            id.into(), 80, 24, store.clone()).unwrap()
    };
    let executor = SshExecutor::default();
    let terminal = connect("actor-one");
    let ctx = context(ExecutionScope::IndependentSsh);
    let preview = context(ExecutionScope::PreviewOnly);
    let allow = || -> InputCheck { Arc::new(|| true) };
    assert!(matches!(executor.start(&terminal, grant(&preview, "exit 0"), preview, allow()),
        Err("Independent SSH execution scope required")));
    assert!(matches!(executor.start(&terminal, grant(&ctx, "exit 0"), ctx.clone(), Arc::new(|| false)),
        Err("SSH execution authorization changed")));
    assert!(terminal.is_alive());

    let result = executor.start(&terminal,
        grant(&ctx, "printf actor-private-stdout; printf actor-private-stderr >&2; exit 7"),
        ctx.clone(), allow()).unwrap();
    let output = tokio::time::timeout(Duration::from_secs(10), result).await.unwrap().unwrap().unwrap();
    assert_eq!(output.exit_code, Some(7));
    assert_eq!(output.stdout, b"actor-private-stdout");
    assert_eq!(output.stderr, b"actor-private-stderr");
    assert!(terminal.is_alive());
    assert!(!String::from_utf8_lossy(&terminal.replay()).contains("actor-private-stdout"));
    assert!(!String::from_utf8_lossy(&terminal.replay()).contains("actor-private-stderr"));

    // The interactive PTY really resumes; the marker is not present in
    // the echoed input because printf assembles it on the remote shell.
    terminal.write(b"printf 'actor-%s\\n' 'survived'\n").unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !String::from_utf8_lossy(&terminal.replay()).contains("actor-survived") {
            assert!(terminal.is_alive());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap();

    // A grant bound to a different approval context is rejected at actor
    // consumption, before sending a remote request; the PTY survives.
    let other_ctx = context(ExecutionScope::IndependentSsh);
    let result = executor.start(&terminal, grant(&ctx, "exit 0"), other_ctx, allow()).unwrap();
    assert!(matches!(tokio::time::timeout(Duration::from_secs(5), result).await.unwrap().unwrap(),
        Err("Tool authorization no longer valid")));
    assert!(terminal.is_alive());

    let second = connect("actor-two");
    let third = connect("actor-three");
    let active = Arc::new(AtomicBool::new(true));
    let checks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let check: InputCheck = {
        let active = active.clone();
        let checks = checks.clone();
        Arc::new(move || {
            checks.fetch_add(1, Ordering::AcqRel);
            active.load(Ordering::Acquire)
        })
    };
    let first_result = executor.start(&terminal, grant(&ctx, "sleep 5"), ctx.clone(), check).unwrap();
    assert!(matches!(executor.start(&terminal, grant(&ctx, "exit 0"), ctx.clone(), allow()),
        Err("SSH actor execution busy")));
    let second_result = executor.start(&second, grant(&ctx, "sleep 5"), ctx.clone(), allow()).unwrap();
    assert!(matches!(executor.start(&third, grant(&ctx, "exit 0"), ctx.clone(), allow()),
        Err("SSH execution capacity reached")));
    // Wait until the executor has entered its checked SSH operation,
    // rather than cancelling solely while it is queued.
    tokio::time::timeout(Duration::from_secs(3), async {
        while checks.load(Ordering::Acquire) < 5 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap();
    active.store(false, Ordering::Release);
    assert!(matches!(tokio::time::timeout(Duration::from_secs(5), first_result).await.unwrap().unwrap(),
        Err("SSH command authorization changed or cancelled")));
    assert!(!terminal.is_alive());
    // Capacity is released after the failed transport has been abandoned.
    let result = executor.start(&third, grant(&ctx, "head -c 32769 /dev/zero"), ctx.clone(), allow()).unwrap();
    assert!(matches!(tokio::time::timeout(Duration::from_secs(5), result).await.unwrap().unwrap(),
        Err("SSH command output limit exceeded")));
    assert!(!third.is_alive());

    // Dropping a caller's receiver requests cancellation. Depending on
    // whether dispatch already occurred, the actor may remain usable
    // (cancelled before dispatch) or close (ambiguous in-flight request).
    drop(second_result);
    second.stop();
    println!("PASS: SSH actor isolated output, resumed PTY, scope/context checks, capacity and fail-closed errors");
}
