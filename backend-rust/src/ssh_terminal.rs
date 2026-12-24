//! Isolated SSH actor. libssh2 performs blocking handshakes in a dedicated worker,
//! then the authenticated shell is polled in nonblocking mode.
//! No SSH credential is stored in the registry or database.

use crate::{
    ssh::{SshCredential, SshTarget, VerifiedSshSession},
    storage::Store,
    terminal::{valid_session_id, InputCheck, input_coordinator::{Coordinator, Source, Operation, Outcome}},
    session_lifecycle::DetachedClock,
    ai_approval::{ApprovedCommand, ApprovalContext, ApprovalPolicy, ExecutionScope},
    ai_ssh_exec::SshOutput,
};
use anyhow::{anyhow, bail, Result};
use std::{
    collections::{HashMap, VecDeque},
    io::{ErrorKind, Read, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tokio::sync::{broadcast, oneshot, Semaphore, OwnedSemaphorePermit};
use zeroize::Zeroizing;

const MAX_SSH_SESSIONS: usize = 8;
/// Applies to both connecting and active PTYs; prevents one account
/// from exhausting every shared remote-session slot.
const MAX_SSH_SESSIONS_PER_OWNER: usize = 3;
const MAX_REPLAY_BYTES: usize = 256 * 1024;
const MAX_INPUT_BYTES: usize = 16 * 1024;
const INPUT_QUEUE: usize = 16;
const POLL_INTERVAL: Duration = Duration::from_millis(12);

enum Command {
    Input(Vec<u8>),
    Resize { cols: u16, rows: u16 },
    Exec(QueuedExec),
}

type ExecResult = Result<SshOutput, &'static str>;
struct QueuedExec {
    grant: ApprovedCommand,
    context: ApprovalContext,
    result: oneshot::Sender<ExecResult>,
    global: OwnedSemaphorePermit,
    actor: OwnedSemaphorePermit,
    queued_until: Instant,
}

struct ExecCompletion {
    result: oneshot::Sender<ExecResult>,
    global: OwnedSemaphorePermit,
    actor: OwnedSemaphorePermit,
}
impl ExecCompletion {
    fn finish(self, outcome: ExecResult) {
        // On success the channel has closed. On failure the caller must
        // first abandon the transport. Release capacity before notification.
        let Self { result, global, actor } = self;
        drop((global, actor));
        let _ = result.send(outcome);
    }
}

// Preserve the original attachment authorization through queueing and
// every nonblocking retry. Never merge bytes from different leases.
struct QueuedCommand {
    command: Command,
    check: Option<InputCheck>,
}

struct PendingCommand {
    queued: QueuedCommand,
    offset: usize,
    attempted: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Admission { Execute, Discard, Stop }

impl PendingCommand {
    fn new(queued: QueuedCommand) -> Self {
        Self { queued, offset: 0, attempted: false }
    }

    fn admission(&self, alive: &AtomicBool) -> Admission {
        if !alive.load(Ordering::Acquire) {
            return Admission::Stop;
        }
        let allowed = self.queued.check.as_ref().is_none_or(|check| check());
        if !alive.load(Ordering::Acquire) { return Admission::Stop; }
        if allowed { Admission::Execute }
        else if self.attempted { Admission::Stop }
        else { Admission::Discard }
    }
}

// Preserve the existing exclusive Exec ordering while using the shared
// coordinator for PTY operations. No Agent input is admitted in this increment.
enum QueueEntry {
    Pty(uuid::Uuid),
    Exec(QueuedCommand),
}

#[derive(Default)]
struct SshInputQueue {
    coordinator: Coordinator,
    order: VecDeque<QueueEntry>,
    checks: HashMap<uuid::Uuid, InputCheck>,
    active: bool,
    closed: bool,
}

impl SshInputQueue {
    fn submit(&mut self, command: Command, check: Option<InputCheck>) -> Result<()> {
        if self.closed { bail!("SSH input queue closed"); }
        if self.order.len() + usize::from(self.active) >= INPUT_QUEUE {
            bail!("SSH input queue is full");
        }
        let admission = match command {
            Command::Input(bytes) if bytes.is_empty() => return Ok(()),
            Command::Input(bytes) => self.coordinator.submit_write(Source::User, &bytes),
            Command::Resize { cols, rows } => self.coordinator.submit_resize(cols, rows),
            command @ Command::Exec(_) => {
                self.order.push_back(QueueEntry::Exec(QueuedCommand { command, check }));
                return Ok(());
            }
        }.map_err(|error| anyhow!("SSH input rejected: {:?}", error))?;
        self.record_admission(admission, check);
        Ok(())
    }

    fn record_admission(&mut self, admission: crate::terminal::input_coordinator::Admission,
        check: Option<InputCheck>) -> Vec<uuid::Uuid> {
        let cancelled = admission.cancelled_agents;
        self.order.retain(|entry| !matches!(entry, QueueEntry::Pty(id) if cancelled.contains(id)));
        for id in &cancelled { self.checks.remove(id); }
        if let Some(check) = check { self.checks.insert(admission.id, check); }
        self.order.push_back(QueueEntry::Pty(admission.id));
        cancelled
    }

    // Test-only admission: production must obtain a one-shot authorized
    // adapter call before exposing Agent writes.
    #[cfg(test)]
    fn submit_agent_fixture(&mut self, bytes: &[u8], check: InputCheck) -> Result<uuid::Uuid> {
        if self.closed || self.order.len() + usize::from(self.active) >= INPUT_QUEUE - 1 {
            bail!("SSH Agent fixture queue unavailable");
        }
        let admission = self.coordinator.submit_write(Source::Agent, bytes)
            .map_err(|error| anyhow!("SSH Agent fixture rejected: {:?}", error))?;
        let id = admission.id;
        self.record_admission(admission, Some(check));
        Ok(id)
    }

    fn take(&mut self) -> Result<Option<(Option<uuid::Uuid>, QueuedCommand)>> {
        if self.closed || self.active { return Ok(None); }
        let Some(entry) = self.order.pop_front() else { return Ok(None) };
        let result = match entry {
            QueueEntry::Exec(command) => (None, command),
            QueueEntry::Pty(id) => {
                let dispatch = self.coordinator.take_next().ok_or_else(|| anyhow!("Missing SSH dispatch"))?;
                if dispatch.id() != id { bail!("SSH dispatch order mismatch"); }
                let command = match dispatch.operation() {
                    Operation::Write(bytes) => Command::Input(bytes.clone()),
                    Operation::Resize { cols, rows } => Command::Resize { cols: *cols, rows: *rows },
                };
                (Some(id), QueuedCommand { command, check: self.checks.remove(&id) })
            }
        };
        self.active = true;
        Ok(Some(result))
    }

    fn finish(&mut self, id: Option<uuid::Uuid>, outcome: Outcome) -> Result<()> {
        if !self.active { bail!("No active SSH operation"); }
        if let Some(id) = id {
            self.coordinator.finish(id, outcome).map_err(|error| anyhow!("SSH completion rejected: {:?}", error))?;
        }
        self.active = false;
        if outcome == Outcome::UnknownAfterIo { self.close(); }
        Ok(())
    }

    fn close(&mut self) {
        self.closed = true;
        self.coordinator.close();
        self.order.clear();
        self.checks.clear();
    }
}

/// No passwords, key material or outbound SSH socket are held by this handle.
pub struct RemoteTerminal {
    pub connection_id: String,
    controls: Arc<Mutex<SshInputQueue>>,
    output: broadcast::Sender<Vec<u8>>,
    replay: Arc<Mutex<VecDeque<u8>>>,
    alive: Arc<AtomicBool>,
    detached: DetachedClock,
    exec_slot: Arc<Semaphore>,
}

impl RemoteTerminal {
    pub fn connect(
        target: SshTarget,
        username: String,
        password: Zeroizing<String>,
        connection_id: String,
        cols: u16,
        rows: u16,
        store: Arc<Store>,
    ) -> Result<Arc<Self>> {
        Self::connect_with_credential(
            target, username, SshCredential::Password(password),
            connection_id, cols, rows, store,
        )
    }

    pub fn connect_with_credential(
        target: SshTarget,
        username: String,
        credential: SshCredential,
        connection_id: String,
        cols: u16,
        rows: u16,
        store: Arc<Store>,
    ) -> Result<Arc<Self>> {
        Self::connect_checked(target, username, credential, connection_id, cols, rows, store, &|| Ok(()))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn connect_checked(
        target: SshTarget, username: String, credential: SshCredential,
        connection_id: String, cols: u16, rows: u16, store: Arc<Store>,
        check: &dyn Fn() -> Result<()>,
    ) -> Result<Arc<Self>> {
        validate_dimensions(cols, rows)?;
        credential.validate()?;
        check()?;
        // Only authenticate after comparing a fresh SSH host key against its pin.
        let ssh = VerifiedSshSession::connect(target, &store)?;
        check()?;
        ssh.authenticate(&username, &credential)?;
        drop(credential);
        check()?;
        let channel = ssh.open_shell(cols, rows)?;
        check()?;
        ssh.set_nonblocking();

        let controls = Arc::new(Mutex::new(SshInputQueue::default()));
        let receiver = controls.clone();
        let (output, _) = broadcast::channel(128);
        let replay = Arc::new(Mutex::new(VecDeque::new()));
        let alive = Arc::new(AtomicBool::new(true));
        let handle = Arc::new(Self {
            connection_id,
            controls,
            output: output.clone(),
            replay: replay.clone(),
            alive: alive.clone(),
            detached: DetachedClock::default(),
            exec_slot: Arc::new(Semaphore::new(1)),
        });
        thread::Builder::new().name("winkterm-ssh-actor".into()).spawn(move || {
            run_actor(ssh, channel, receiver, output, replay, alive);
        })?;
        Ok(handle)
    }

    pub fn write(&self, data: &[u8]) -> Result<()> {
        self.write_checked(data, None)
    }

    pub(crate) fn write_checked(&self, data: &[u8], check: Option<InputCheck>) -> Result<()> {
        if data.len() > MAX_INPUT_BYTES {
            bail!("SSH input message exceeds limit");
        }
        self.send(Command::Input(data.to_vec()), check)
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        self.resize_checked(cols, rows, None)
    }

    pub(crate) fn resize_checked(&self, cols: u16, rows: u16, check: Option<InputCheck>) -> Result<()> {
        validate_dimensions(cols, rows)?;
        self.send(Command::Resize { cols, rows }, check)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Vec<u8>> {
        self.output.subscribe()
    }

    pub fn replay(&self) -> Vec<u8> {
        self.replay
            .lock()
            .map(|items| items.iter().copied().collect())
            .unwrap_or_default()
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    pub fn stop(&self) {
        self.alive.store(false, Ordering::Release);
        if let Ok(mut queue) = self.controls.lock() { queue.close(); }
    }

    /// Internal one-shot admission. The caller must bind check to the
    /// original owner, target instance, route and live lease. The actor
    /// consumes the exact grant immediately before sending exec.
    pub(crate) fn queue_exec(&self, grant: ApprovedCommand, context: ApprovalContext,
        check: InputCheck, global: OwnedSemaphorePermit)
        -> Result<oneshot::Receiver<ExecResult>, &'static str>
    {
        if context.scope() != ExecutionScope::IndependentSsh {
            return Err("Independent SSH execution scope required");
        }
        if !self.is_alive() || !check() { return Err("SSH execution authorization changed"); }
        let actor = self.exec_slot.clone().try_acquire_owned().map_err(|_| "SSH actor execution busy")?;
        let (result, receiver) = oneshot::channel();
        let request = QueuedExec { grant, context, result, global, actor,
            queued_until: Instant::now() + Duration::from_secs(2) };
        self.send(Command::Exec(request), Some(check)).map_err(|_| "SSH execution queue unavailable")?;
        Ok(receiver)
    }

    fn send(&self, command: Command, check: Option<InputCheck>) -> Result<()> {
        if !self.is_alive() {
            bail!("SSH session is closed");
        }
        let mut queue = self.controls.lock().map_err(|_| anyhow!("SSH input queue poisoned"))?;
        if !self.is_alive() { bail!("SSH session is closed"); }
        queue.submit(command, check)
    }
}

// A completed handshake may outlive the cancelled HTTP waiter. When the
// last handle is dropped without publication, stop its orphan actor.
impl Drop for RemoteTerminal {
    fn drop(&mut self) { self.stop(); }
}

fn validate_dimensions(cols: u16, rows: u16) -> Result<()> {
    if !(20..=500).contains(&cols) || !(5..=200).contains(&rows) {
        bail!("Invalid SSH PTY dimensions");
    }
    Ok(())
}

fn append_replay(replay: &Mutex<VecDeque<u8>>, bytes: &[u8]) {
    if let Ok(mut history) = replay.lock() {
        history.extend(bytes.iter().copied());
        while history.len() > MAX_REPLAY_BYTES {
            history.pop_front();
        }
    }
}

fn emit(
    output: &broadcast::Sender<Vec<u8>>,
    replay: &Mutex<VecDeque<u8>>,
    bytes: &[u8],
) {
    append_replay(replay, bytes);
    let _ = output.send(bytes.to_vec());
}

fn run_actor(
    session: VerifiedSshSession,
    mut channel: ssh2::Channel,
    rx: Arc<Mutex<SshInputQueue>>,
    output: broadcast::Sender<Vec<u8>>,
    replay: Arc<Mutex<VecDeque<u8>>>,
    alive: Arc<AtomicBool>,
) {
    let mut pending: Option<PendingCommand> = None;
    let mut active_id = None;
    let finish = |id, outcome| -> Result<()> {
        rx.lock().map_err(|_| anyhow!("SSH input queue poisoned"))?.finish(id, outcome)
    };
    let mut scratch = [0u8; 4096];
    let mut failed_exec: Option<(ExecCompletion, &'static str)> = None;
    while alive.load(Ordering::Acquire) {
        // Only one in-flight command, preserving FIFO and the exact
        // write buffer across libssh2 EAGAIN. Always service remote reads.
        if pending.is_none() {
            let next = match rx.lock() {
                Ok(mut queue) => queue.take(),
                Err(_) => break,
            };
            match next {
                Ok(Some((id, command))) => {
                    active_id = id;
                    pending = Some(PendingCommand::new(command));
                }
                Ok(None) => {}
                Err(_) => break,
            }
        }

        // Exclusive operation: pause PTY IO until the exec channel closes.
        // Never resume the PTY after an ambiguous partial SSH operation.
        if pending.as_ref().is_some_and(|item| matches!(&item.queued.command, Command::Exec(_))) {
            let item = pending.take().expect("matched exec");
            let QueuedCommand { command: Command::Exec(request), check } = item.queued else {
                unreachable!("matched exec");
            };
            let QueuedExec { grant, context, result, global, actor, queued_until } = request;
            let completion = ExecCompletion { result, global, actor };
            let allowed = || alive.load(Ordering::Acquire) &&
                !completion.result.is_closed() && check.as_ref().is_some_and(|check| check()) &&
                alive.load(Ordering::Acquire);
            if Instant::now() >= queued_until || !allowed() {
                if finish(None, Outcome::RejectedBeforeIo).is_err() { break; }
                completion.finish(Err("SSH execution cancelled before dispatch"));
                continue;
            }
            let proposal = match grant.into_parts(&context, ApprovalPolicy::Ask, Instant::now()) {
                Ok((_, proposal)) => proposal,
                Err(message) => {
                    if finish(None, Outcome::RejectedBeforeIo).is_err() { break; }
                    completion.finish(Err(message));
                    continue;
                }
            };
            let outcome = session.execute_actor_channel(&proposal, allowed);
            match outcome {
                Ok(output) => {
                    if finish(None, Outcome::Completed).is_err() { break; }
                    completion.finish(Ok(output));
                }
                Err(message) => {
                    failed_exec = Some((completion, message));
                    break;
                }
            }
            continue;
        }

        if let Some(item) = &mut pending {
            let complete = match item.admission(&alive) {
                Admission::Stop => break,
                Admission::Discard => true,
                Admission::Execute => {
                    // Once an OS/library call has been attempted, losing
                    // authorization closes the actor instead of retrying
                    // or interleaving a potentially partial command.
                    item.attempted = true;
                    match &item.queued.command {
                        Command::Exec(_) => unreachable!("handled by exclusive exec path"),
                        Command::Resize { cols, rows } => {
                            match channel.request_pty_size((*cols).into(), (*rows).into(), None, None) {
                                Ok(()) => true,
                                Err(err) if err.code() == ssh2::ErrorCode::Session(-37) => false,
                                Err(_) => break,
                            }
                        }
                        Command::Input(bytes) => {
                            if item.offset == bytes.len() { true } else {
                                let end = (item.offset + 4096).min(bytes.len());
                                match channel.write(&bytes[item.offset..end]) {
                                    Ok(n) => {
                                        item.offset += n;
                                        item.offset == bytes.len()
                                    }
                                    Err(err) if err.kind() == ErrorKind::WouldBlock => false,
                                    Err(_) => break,
                                }
                            }
                        }
                    }
                }
            };
            if complete {
                let outcome = if item.attempted { Outcome::Completed } else { Outcome::RejectedBeforeIo };
                if finish(active_id.take(), outcome).is_err() { break; }
                pending = None;
            }
        }

        match channel.read(&mut scratch) {
            Ok(n) if n > 0 => emit(&output, &replay, &scratch[..n]),
            Ok(_) => {}
            Err(err) if err.kind() == ErrorKind::WouldBlock => {}
            Err(_) => break,
        }
        // stderr is a separate ssh2 stream; forward both to the same xterm.
        match channel.stderr().read(&mut scratch) {
            Ok(n) if n > 0 => emit(&output, &replay, &scratch[..n]),
            Ok(_) => {}
            Err(err) if err.kind() == ErrorKind::WouldBlock => {}
            Err(_) => break,
        }
        if channel.eof() {
            break;
        }
        thread::sleep(POLL_INTERVAL);
    }
    alive.store(false, Ordering::Release);
    emit(&output, &replay, b"\r\n[SSH session closed]\r\n");
    // Abandon the transport before returning any executing error.
    // Drop queued requests without executing them.
    drop(channel);
    drop(session);
    if let Ok(mut queue) = rx.lock() {
        if queue.active { let _ = queue.finish(active_id, Outcome::UnknownAfterIo); }
        queue.close();
    }
    if let Some((completion, message)) = failed_exec {
        completion.finish(Err(message));
    }
}

enum Slot {
    Connecting { connection_id: String, owner_id: String, digest: Option<[u8; 32]> },
    Ready { terminal: Arc<RemoteTerminal>, owner_id: String, digest: Option<[u8; 32]> },
}

impl Slot {
    fn owner_id(&self) -> &str {
        match self {
            Slot::Connecting { owner_id, .. } | Slot::Ready { owner_id, .. } => owner_id,
        }
    }
}

#[derive(Default)]
pub struct RemoteSessions {
    slots: Mutex<HashMap<String, Slot>>,
    shutting_down: AtomicBool,
}

impl RemoteSessions {
    pub fn reserve(&self, id: &str, connection_id: &str) -> Result<()> {
        self.reserve_owned(id, connection_id, "legacy-admin")
    }

    pub fn reserve_owned(&self, id: &str, connection_id: &str, owner_id: &str) -> Result<()> {
        self.reserve_bound(id, connection_id, owner_id, None)
    }

    /// Trusted in-process reservation with an explicit authenticated credential
    /// digest. The caller must verify the credential and coordinate local/SSH
    /// namespace admission; this method alone does not authenticate anyone.
    pub fn reserve_for_credential(&self, id: &str, connection_id: &str, owner_id: &str, digest: [u8; 32]) -> Result<()> {
        self.reserve_bound(id, connection_id, owner_id, Some(digest))
    }

    pub(crate) fn reserve_bound(&self, id: &str, connection_id: &str, owner_id: &str, digest: Option<[u8; 32]>) -> Result<()> {
        if !valid_session_id(id) || !valid_session_id(connection_id)
            || owner_id.is_empty() || owner_id.len() > 64
        {
            bail!("Invalid SSH session or connection ID");
        }
        let mut slots = self.slots.lock().map_err(|_| anyhow!("SSH registry poisoned"))?;
        if self.shutting_down.load(Ordering::Acquire) { bail!("SSH registry is shutting down"); }
        if slots.contains_key(id) {
            bail!("SSH session ID is already in use");
        }
        if slots.len() >= MAX_SSH_SESSIONS {
            bail!("Too many SSH sessions");
        }
        if slots.values().filter(|slot| slot.owner_id() == owner_id).count()
            >= MAX_SSH_SESSIONS_PER_OWNER {
            bail!("This WinkTerm account has reached its SSH session limit");
        }
        slots.insert(id.to_owned(), Slot::Connecting { connection_id: connection_id.to_owned(), owner_id: owner_id.to_owned(), digest });
        Ok(())
    }

    pub fn finish(&self, id: &str, terminal: Arc<RemoteTerminal>) -> Result<()> {
        let mut slots = self.slots.lock().map_err(|_| anyhow!("SSH registry poisoned"))?;
        // A previous slow SSH connect must not occupy a newer reservation
        // that happens to reuse the same externally supplied session ID.
        let binding = match slots.get(id) {
            Some(Slot::Connecting { connection_id, owner_id, digest })
                if connection_id == &terminal.connection_id => Some((owner_id.clone(), *digest)),
            _ => None,
        };
        if let Some((owner_id, digest)) = binding {
            terminal.detached.touch();
            slots.insert(id.to_owned(), Slot::Ready { terminal, owner_id, digest });
            Ok(())
        } else {
            terminal.stop();
            bail!("SSH session reservation was replaced or cancelled")
        }
    }

    pub fn cancel(&self, id: &str, connection_id: &str) {
        if let Ok(mut slots) = self.slots.lock() {
            if matches!(slots.get(id),
                Some(Slot::Connecting { connection_id: pending, .. }) if pending == connection_id
            ) {
                slots.remove(id);
            }
        }
    }

    pub fn get(&self, id: &str, connection_id: &str) -> Option<Arc<RemoteTerminal>> {
        self.slots.lock().ok().and_then(|slots| {
            match slots.get(id) {
                Some(Slot::Ready { terminal, .. }) if terminal.connection_id == connection_id
                    && terminal.is_alive() => {
                    terminal.detached.touch();
                    Some(terminal.clone())
                },
                _ => None,
            }
        })
    }

    pub fn get_owned(
        &self, id: &str, connection_id: &str, principal: &str, admin: bool,
    ) -> Option<Arc<RemoteTerminal>> {
        self.slots.lock().ok().and_then(|slots| match slots.get(id) {
            Some(Slot::Ready { terminal, owner_id, .. })
                if (admin || owner_id == principal)
                    && terminal.connection_id == connection_id && terminal.is_alive() => {
                    terminal.detached.touch();
                    Some(terminal.clone())
                },
            _ => None,
        })
    }

    pub fn owns(&self, id: &str, principal: &str, admin: bool) -> bool {
        self.slots.lock().is_ok_and(|slots| slots.get(id)
            .is_some_and(|slot| admin || slot.owner_id() == principal))
    }

    pub fn has_id(&self, id: &str) -> bool {
        self.slots.lock().is_ok_and(|slots| slots.contains_key(id))
    }

    pub fn list(&self) -> Vec<(String, String)> {
        self.list_visible("legacy-admin", true)
    }

    pub fn list_visible(&self, principal: &str, admin: bool) -> Vec<(String, String)> {
        self.slots.lock().map(|slots| slots.iter().filter_map(|(id, slot)| match slot {
            Slot::Ready { terminal, owner_id, .. } if terminal.is_alive() && (admin || owner_id == principal) =>
                Some((id.clone(), terminal.connection_id.clone())),
            _ => None,
        }).collect()).unwrap_or_default()
    }

    /// Reclaim finished or detached-idle remote actors; connecting slots
    /// belong to the request reservation guard and are not timed out here.
    pub fn reap(&self) -> Result<usize> {
        self.reap_at(Instant::now())
    }

    fn reap_at(&self, now: Instant) -> Result<usize> {
        let removed = {
            let mut slots = self.slots.lock().map_err(|_| anyhow!("SSH registry poisoned"))?;
            let mut removed = Vec::new();
            slots.retain(|_, slot| match slot {
                Slot::Connecting { .. } => true,
                Slot::Ready { terminal, .. } => {
                    let keep = terminal.is_alive() && !terminal.detached.observe(now, Arc::strong_count(terminal) > 1);
                    if !keep { removed.push(terminal.clone()); }
                    keep
                }
            });
            removed
        };
        for terminal in &removed { terminal.stop(); }
        Ok(removed.len())
    }

    /// Remote PTY teardown requires the original connection capability,
    /// not just the public session ID and the shared HTTP access key.
    pub fn close_with_connection_id(&self, id: &str, connection_id: &str) -> bool {
        self.close_owned(id, connection_id, "legacy-admin", true)
    }

    pub fn close_owned(&self, id: &str, connection_id: &str, principal: &str, admin: bool) -> bool {
        let slot = self.slots.lock().ok().and_then(|mut slots| {
            let permitted = slots.get(id).is_some_and(|slot| {
                if !(admin || slot.owner_id() == principal) { return false; }
                match slot {
                    Slot::Connecting { connection_id: pending, .. } => pending == connection_id,
                    Slot::Ready { terminal, .. } => terminal.connection_id == connection_id,
                }
            });
            if permitted { slots.remove(id) } else { None }
        });
        if let Some(Slot::Ready { terminal, .. }) = &slot {
            terminal.stop();
        }
        slot.is_some()
    }

    /// Reclaim both connecting reservations and ready remote PTYs owned by
    /// an account after key rotation/revocation. Outstanding slow SSH
    /// connection attempts fail on finish because their slots disappear.
    /// Do not hold the registry mutex while signaling SSH actor workers.
    pub fn close_all_owned(&self, owner: &str) -> Result<usize> {
        self.close_owned_matching(owner, |_| true)
    }

    pub(crate) fn close_generation(&self, owner: &str, digest: &[u8; 32]) -> Result<usize> {
        self.close_owned_matching(owner, |slot| match slot {
            Slot::Connecting { digest: bound, .. } | Slot::Ready { digest: bound, .. } =>
                bound.as_ref() == Some(digest),
        })
    }

    pub(crate) fn reservation_matches(&self, id: &str, connection: &str) -> bool {
        self.slots.lock().is_ok_and(|slots| matches!(slots.get(id),
            Some(Slot::Connecting { connection_id, .. }) if connection_id == connection))
    }

    fn close_owned_matching(&self, owner: &str, matches_generation: impl Fn(&Slot) -> bool) -> Result<usize> {
        let removed = {
            let mut slots = self.slots.lock()
                .map_err(|_| anyhow!("SSH registry poisoned"))?;
            let mut terminals = Vec::new();
            let mut removed_count = 0;
            slots.retain(|_, slot| {
                if slot.owner_id() == owner && matches_generation(slot) {
                    removed_count += 1;
                    if let Slot::Ready { terminal, .. } = slot {
                        terminals.push(terminal.clone());
                    }
                    false
                } else {
                    true
                }
            });
            (terminals, removed_count)
        };
        for terminal in &removed.0 {
            terminal.stop();
        }
        Ok(removed.1)
    }

    /// Cancel pending handshakes, stop existing SSH actors, refuse new
    /// reservations. Remote process termination is best effort, not promised.
    pub fn shutdown(&self) -> Result<()> {
        let removed = {
            let mut slots = self.slots.lock().map_err(|_| anyhow!("SSH registry poisoned"))?;
            self.shutting_down.store(true, Ordering::Release);
            std::mem::take(&mut *slots)
        };
        for slot in removed.into_values() {
            if let Slot::Ready { terminal, .. } = slot { terminal.stop(); }
        }
        Ok(())
    }

    pub fn close(&self, id: &str) -> bool {
        let slot = self.slots.lock().ok().and_then(|mut slots| slots.remove(id));
        if let Some(Slot::Ready { terminal, .. }) = &slot {
            terminal.stop();
        }
        slot.is_some()
    }
}

impl Drop for RemoteSessions {
    fn drop(&mut self) {
        if let Ok(slots) = self.slots.get_mut() {
            for slot in slots.values() {
                if let Slot::Ready { terminal, .. } = slot {
                    terminal.stop();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ids_and_limits_before_network_io() {
        let sessions = RemoteSessions::default();
        assert!(sessions.reserve("../escape", "connection").is_err());
        assert!(sessions.reserve("ssh-1", "").is_err());
        sessions.reserve("ssh-1", "conn-1").unwrap();
        assert!(sessions.reserve("ssh-1", "conn-2").is_err());
        assert!(sessions.has_id("ssh-1"));
        assert!(sessions.close("ssh-1"));
        assert!(!sessions.close("ssh-1"));
    }

    #[test]
    fn stale_connect_attempt_cannot_cancel_new_reservation() {
        let sessions = RemoteSessions::default();
        sessions.reserve("ssh-1", "old-conn").unwrap();
        sessions.cancel("ssh-1", "old-conn");
        sessions.reserve("ssh-1", "new-conn").unwrap();
        sessions.cancel("ssh-1", "old-conn");
        assert!(sessions.has_id("ssh-1"));
        assert!(!sessions.close_with_connection_id("ssh-1", "old-conn"));
        assert!(sessions.has_id("ssh-1"));
        assert!(sessions.close_with_connection_id("ssh-1", "new-conn"));
    }

    #[test]
    fn shared_access_key_alone_cannot_close_other_ssh_reservations() {
        let sessions = RemoteSessions::default();
        sessions.reserve("ssh-test", "private-connection-id").unwrap();
        assert!(!sessions.close_with_connection_id("ssh-test", ""));
        assert!(!sessions.close_with_connection_id("ssh-test", "incorrect"));
        assert!(sessions.has_id("ssh-test"));
        assert!(sessions.close_with_connection_id("ssh-test", "private-connection-id"));
    }

    #[test]
    fn late_ssh_connect_cannot_replace_a_newer_reservation() {
        let sessions = RemoteSessions::default();
        sessions.reserve("ssh-reused", "old-conn").unwrap();
        sessions.cancel("ssh-reused", "old-conn");
        sessions.reserve("ssh-reused", "new-conn").unwrap();

        // Fabricate the old handle without opening a real network socket.
        let controls = Arc::new(Mutex::new(SshInputQueue::default()));
        let (output, _) = broadcast::channel(2);
        let alive = Arc::new(AtomicBool::new(true));
        let old = Arc::new(RemoteTerminal {
            connection_id: "old-conn".to_owned(),
            controls,
            output,
            replay: Arc::new(Mutex::new(VecDeque::new())),
            alive: alive.clone(),
            detached: DetachedClock::default(),
            exec_slot: Arc::new(Semaphore::new(1)),
        });
        assert!(sessions.finish("ssh-reused", old).is_err());
        assert!(!alive.load(Ordering::Acquire));
        assert!(sessions.has_id("ssh-reused"));
        assert!(sessions.close_with_connection_id("ssh-reused", "new-conn"));
    }

    #[test]
    fn bounded_replay_discards_oldest_bytes() {
        let history = Mutex::new(VecDeque::new());
        append_replay(&history, &vec![b'a'; MAX_REPLAY_BYTES + 10]);
        let data: Vec<u8> = history.lock().unwrap().iter().copied().collect();
        assert_eq!(data.len(), MAX_REPLAY_BYTES);
    }

    #[test]
    fn cannot_enqueue_unbounded_input() {
        let controls = Arc::new(Mutex::new(SshInputQueue::default()));
        let (output, _) = broadcast::channel(2);
        let terminal = RemoteTerminal {
            connection_id: "bounded".into(), controls, output,
            replay: Arc::new(Mutex::new(VecDeque::new())),
            alive: Arc::new(AtomicBool::new(true)),
            detached: DetachedClock::default(),
            exec_slot: Arc::new(Semaphore::new(1)),
        };
        assert!(terminal.write(&vec![0; MAX_INPUT_BYTES + 1]).is_err());
        for _ in 0..INPUT_QUEUE {
            terminal.write(&vec![0; MAX_INPUT_BYTES]).unwrap();
        }
        assert!(terminal.resize(80, 24).is_err());
        {
            let mut queue = terminal.controls.lock().unwrap();
            let (id, _) = queue.take().unwrap().unwrap();
            assert!(terminal.alive.load(Ordering::Acquire));
            assert_eq!(queue.order.len(), INPUT_QUEUE - 1);
            assert!(queue.submit(Command::Input(b"overflow".to_vec()), None).is_err());
            queue.finish(id, Outcome::Completed).unwrap();
        }
        assert!(terminal.resize(80, 24).is_ok());
        terminal.stop();
        assert!(terminal.write(b"closed").is_err());
    }

    #[test]
    fn ssh_queue_retains_active_dispatch_and_seals_uncertain_io() {
        let mut queue = SshInputQueue::default();
        queue.submit(Command::Input(b"first".to_vec()), None).unwrap();
        queue.submit(Command::Resize { cols: 90, rows: 30 }, None).unwrap();
        let (id, command) = queue.take().unwrap().unwrap();
        assert!(matches!(command.command, Command::Input(bytes) if bytes == b"first"));
        assert!(queue.take().unwrap().is_none());
        queue.finish(id, Outcome::UnknownAfterIo).unwrap();
        assert!(queue.take().unwrap().is_none());
        assert!(queue.submit(Command::Input(b"retry".to_vec()), None).is_err());
        assert!(queue.checks.is_empty());
        assert_eq!(queue.coordinator.outstanding(), 0);
    }

    #[test]
    fn user_input_removes_cancelled_agent_order_entries_and_checks() {
        let mut queue = SshInputQueue::default();
        let first = queue.submit_agent_fixture(b"agent one", Arc::new(|| true)).unwrap();
        let second = queue.submit_agent_fixture(b"agent two", Arc::new(|| true)).unwrap();
        queue.submit(Command::Input(b"user".to_vec()), Some(Arc::new(|| true))).unwrap();
        assert!(!queue.checks.contains_key(&first));
        assert!(!queue.checks.contains_key(&second));
        assert_eq!(queue.order.len(), 1);
        let (id, command) = queue.take().unwrap().unwrap();
        assert!(matches!(command.command, Command::Input(bytes) if bytes == b"user"));
        assert!(command.check.is_some());
        queue.finish(id, Outcome::Completed).unwrap();
        assert!(queue.take().unwrap().is_none());
        assert!(queue.checks.is_empty());
    }

    #[test]
    fn active_agent_fixture_is_not_interleaved_by_user_resize() {
        let mut queue = SshInputQueue::default();
        let first = queue.submit_agent_fixture(b"active", Arc::new(|| true)).unwrap();
        let (id, _) = queue.take().unwrap().unwrap();
        assert_eq!(id, Some(first));
        let queued = queue.submit_agent_fixture(b"queued", Arc::new(|| true)).unwrap();
        queue.submit(Command::Resize { cols: 100, rows: 40 }, None).unwrap();
        assert!(!queue.checks.contains_key(&queued));
        assert!(queue.take().unwrap().is_none());
        queue.finish(id, Outcome::Completed).unwrap();
        let (id, command) = queue.take().unwrap().unwrap();
        assert!(matches!(command.command, Command::Resize { cols: 100, rows: 40 }));
        queue.finish(id, Outcome::Completed).unwrap();
        assert!(queue.take().unwrap().is_none());
    }

    #[test]
    fn agent_fixture_reserves_user_capacity_and_close_clears_metadata() {
        let mut queue = SshInputQueue::default();
        for _ in 0..INPUT_QUEUE - 1 {
            queue.submit_agent_fixture(b"fixture", Arc::new(|| true)).unwrap();
        }
        assert!(queue.submit_agent_fixture(b"overflow", Arc::new(|| true)).is_err());
        queue.submit(Command::Input(b"user".to_vec()), None).unwrap();
        assert_eq!(queue.order.len(), 1);
        assert!(queue.checks.is_empty());
        queue.close();
        assert!(queue.order.is_empty());
        assert!(queue.take().unwrap().is_none());
        assert!(queue.submit_agent_fixture(b"closed", Arc::new(|| true)).is_err());
    }

    #[test]
    fn pending_authorization_is_independent_and_rechecked_before_retry() {
        let alive = AtomicBool::new(true);
        let valid = Arc::new(AtomicBool::new(true));
        let check: InputCheck = {
            let valid = valid.clone();
            Arc::new(move || valid.load(Ordering::Acquire))
        };
        let mut input = PendingCommand::new(QueuedCommand {
            command: Command::Input(vec![b'x'; 8192]), check: Some(check.clone()),
        });
        let resize = PendingCommand::new(QueuedCommand {
            command: Command::Resize { cols: 80, rows: 24 }, check: Some(check),
        });
        let other = PendingCommand::new(QueuedCommand {
            command: Command::Input(b"other".to_vec()), check: Some(Arc::new(|| true)),
        });
        assert_eq!(input.admission(&alive), Admission::Execute);
        valid.store(false, Ordering::Release);
        assert_eq!(input.admission(&alive), Admission::Discard);
        assert_eq!(resize.admission(&alive), Admission::Discard);
        assert_eq!(other.admission(&alive), Admission::Execute);
        valid.store(true, Ordering::Release);
        input.attempted = true;
        input.offset = 4096;
        assert_eq!(input.admission(&alive), Admission::Execute);
        valid.store(false, Ordering::Release);
        assert_eq!(input.admission(&alive), Admission::Stop);
        input.offset = 0; // EAGAIN may have made hidden protocol progress.
        assert_eq!(input.admission(&alive), Admission::Stop);
        alive.store(false, Ordering::Release);
        assert_eq!(other.admission(&alive), Admission::Stop);
    }

    #[test]
    fn pending_command_uses_exact_live_token_after_rotation() {
        use crate::{auth::principal_for_digest_live, config::{Config, Role, parse_rbac_accounts}};
        use sha2::{Digest, Sha256};
        let cfg = Arc::new(Config {
            bind: "127.0.0.1:0".parse().unwrap(), access_key: String::new(),
            allowed_origins: vec![], database_path: ":memory:".into(),
            rbac_accounts: Some(parse_rbac_accounts(&serde_json::json!([
                {"id":"root","role":"admin","token":"a".repeat(40)},
                {"id":"alice","role":"operator","token":"b".repeat(40)}
            ]).to_string()).unwrap()),
        });
        let store = Arc::new(Store::in_memory().unwrap());
        let digest: [u8;32] = Sha256::digest("b".repeat(40).as_bytes()).into();
        let check: InputCheck = {
            let cfg = cfg.clone();
            let store = store.clone();
            Arc::new(move || principal_for_digest_live(&digest, &cfg, &store)
                .is_some_and(|p| p.id == "alice" && p.role.permits(Role::Operator)))
        };
        let mut pending = PendingCommand::new(QueuedCommand {
            command: Command::Resize { cols: 80, rows: 24 }, check: Some(check),
        });
        let alive = AtomicBool::new(true);
        assert_eq!(pending.admission(&alive), Admission::Execute);
        pending.attempted = true;
        store.rotate_api_token(&cfg, "alice", Sha256::digest("c".repeat(40).as_bytes()).into()).unwrap();
        assert_eq!(pending.admission(&alive), Admission::Stop);
    }
}


#[cfg(test)]
mod rbac_owner_tests {
    use super::*;
    #[test]
    fn operators_only_see_and_close_owned_ssh_reservations() {
        let sessions = RemoteSessions::default();
        sessions.reserve_owned("ssh-alice", "conn-alice", "alice").unwrap();
        sessions.reserve_owned("ssh-bob", "conn-bob", "bob").unwrap();
        assert!(sessions.owns("ssh-alice", "alice", false));
        assert!(!sessions.owns("ssh-alice", "bob", false));
        assert!(sessions.owns("ssh-alice", "root", true));
        assert!(!sessions.close_owned("ssh-alice", "conn-alice", "bob", false));
        assert!(sessions.has_id("ssh-alice"));
        assert!(sessions.close_owned("ssh-alice", "conn-alice", "alice", false));
        assert!(sessions.close_owned("ssh-bob", "conn-bob", "root", true));
    }
}


#[cfg(test)]
mod account_resource_tests {
    use super::*;

    #[test]
    fn revoking_user_closes_only_their_reservations_and_frees_quota() {
        let sessions = RemoteSessions::default();
        sessions.reserve_owned("alice-1", "cap1", "alice").unwrap();
        sessions.reserve_owned("alice-2", "cap2", "alice").unwrap();
        sessions.reserve_owned("alice-3", "cap3", "alice").unwrap();
        sessions.reserve_owned("bob-1", "cap4", "bob").unwrap();
        assert!(sessions.reserve_owned("alice-4", "cap5", "alice").is_err());
        assert_eq!(sessions.close_all_owned("alice").unwrap(), 3);
        assert!(!sessions.has_id("alice-1"));
        assert!(!sessions.has_id("alice-2"));
        assert!(!sessions.has_id("alice-3"));
        assert!(sessions.has_id("bob-1"));
        assert_eq!(sessions.close_all_owned("alice").unwrap(), 0);
        sessions.reserve_owned("alice-4", "cap5", "alice").unwrap();
        assert!(sessions.close_all_owned("bob").unwrap() == 1);
    }

    #[test]
    fn account_cleanup_stops_running_terminal_and_preserves_other_account() {
        let sessions = RemoteSessions::default();
        sessions.reserve_owned("alice-pty", "cap-alice", "alice").unwrap();
        sessions.reserve_owned("bob-pty", "cap-bob", "bob").unwrap();
        let controls = Arc::new(Mutex::new(SshInputQueue::default()));
        let (output, _) = broadcast::channel(2);
        let alive = Arc::new(AtomicBool::new(true));
        let terminal = Arc::new(RemoteTerminal {
            connection_id: "cap-alice".to_owned(),
            controls,
            output,
            replay: Arc::new(Mutex::new(VecDeque::new())),
            alive: alive.clone(),
            detached: DetachedClock::default(),
            exec_slot: Arc::new(Semaphore::new(1)),
        });
        sessions.finish("alice-pty", terminal).unwrap();
        assert_eq!(sessions.close_all_owned("alice").unwrap(), 1);
        assert!(!alive.load(Ordering::Acquire));
        assert!(sessions.has_id("bob-pty"));
        assert!(!sessions.get_owned("alice-pty", "cap-alice", "alice", false).is_some());
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use crate::session_lifecycle::DETACHED_GRACE;

    fn fake_terminal(id: &str) -> Arc<RemoteTerminal> {
        let controls = Arc::new(Mutex::new(SshInputQueue::default()));
        let (output, _) = broadcast::channel(2);
        Arc::new(RemoteTerminal {
            connection_id: id.into(), controls, output,
            replay: Arc::new(Mutex::new(VecDeque::new())),
            alive: Arc::new(AtomicBool::new(true)),
            detached: DetachedClock::default(),
            exec_slot: Arc::new(Semaphore::new(1)),
        })
    }

    #[test]
    fn sweep_preserves_connecting_and_held_sessions_and_reclaims_dead_ones() {
        let registry = RemoteSessions::default();
        for (id, conn) in [("dead","conn-d"), ("idle","conn-i"), ("held","conn-h"), ("connecting","conn-c")] {
            registry.reserve_owned(id, conn, "alice").or_else(|_| registry.reserve_owned(id, conn, "bob")).unwrap();
        }
        let dead = fake_terminal("conn-d");
        registry.finish("dead", dead.clone()).unwrap();
        dead.alive.store(false, Ordering::Release);
        let idle = fake_terminal("conn-i");
        registry.finish("idle", idle.clone()).unwrap();
        let idle_alive = idle.alive.clone();
        drop(idle);
        let held = fake_terminal("conn-h");
        registry.finish("held", held.clone()).unwrap();
        let now = Instant::now();
        assert_eq!(registry.reap_at(now + DETACHED_GRACE).unwrap(), 2);
        assert!(!idle_alive.load(Ordering::Acquire));
        assert!(!registry.has_id("dead"));
        assert!(!registry.has_id("idle"));
        assert!(registry.has_id("held"));
        assert!(registry.has_id("connecting"));
        drop(held);
        assert_eq!(registry.reap_at(now + DETACHED_GRACE * 2).unwrap(), 1);
        assert!(registry.has_id("connecting"));
        registry.reserve_owned("replacement", "conn-r", "alice").unwrap();
    }
}

#[cfg(test)]
mod generation_tests {
    use super::*;

    #[test]
    fn late_cleanup_removes_only_displaced_generation_including_ready_slots() {
        let registry = RemoteSessions::default();
        registry.reserve_bound("old-ready", "conn-old", "alice", Some([1;32])).unwrap();
        registry.reserve_bound("old-pending", "conn-pending", "alice", Some([1;32])).unwrap();
        registry.reserve_bound("new", "conn-new", "alice", Some([2;32])).unwrap();
        registry.reserve_bound("other", "conn-other", "bob", Some([1;32])).unwrap();
        let controls = Arc::new(Mutex::new(SshInputQueue::default()));
        let (output, _) = broadcast::channel(2);
        let alive = Arc::new(AtomicBool::new(true));
        let ready = Arc::new(RemoteTerminal {
            connection_id: "conn-old".into(), controls, output,
            replay: Arc::new(Mutex::new(VecDeque::new())),
            alive: alive.clone(), detached: DetachedClock::default(),
            exec_slot: Arc::new(Semaphore::new(1)),
        });
        registry.finish("old-ready", ready).unwrap();
        assert_eq!(registry.close_generation("alice", &[1;32]).unwrap(), 2);
        assert!(!alive.load(Ordering::Acquire));
        assert!(!registry.reservation_matches("old-pending", "conn-pending"));
        assert!(registry.reservation_matches("new", "conn-new"));
        assert!(registry.reservation_matches("other", "conn-other"));
        assert_eq!(registry.close_generation("alice", &[1;32]).unwrap(), 0);
    }
}

#[cfg(test)]
mod desktop_remote_shutdown_tests {
    use super::*;
    #[test]
    fn shutdown_cancels_connecting_slots_and_prevents_new_reservations() {
        let sessions=RemoteSessions::default();
        sessions.reserve_owned("first","conn","owner").unwrap();
        sessions.shutdown().unwrap();
        assert!(!sessions.has_id("first"));
        assert!(sessions.reserve_owned("second","conn2","owner").is_err());
    }
}
