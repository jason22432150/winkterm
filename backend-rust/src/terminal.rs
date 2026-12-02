//! Bounded, reconnectable local PTY sessions.
//! SSH, agent command interception and persistent PTYs are intentionally
//! disabled until their authorization and lifecycle tests are in place.

use anyhow::{anyhow, bail, Result};
use crate::session_lifecycle::DetachedClock;
use std::time::Instant;
use portable_pty::{native_pty_system, Child, CommandBuilder, PtySize};
use std::{
    collections::{HashMap, VecDeque},
    io::{Read, Write},
    sync::{Arc, Mutex, atomic::{AtomicBool, AtomicUsize, Ordering}, mpsc::{self, Receiver, SyncSender, RecvTimeoutError, TrySendError}},
};
use tokio::sync::broadcast;

const MAX_REPLAY_BYTES: usize = 256 * 1024;
const MAX_LOCAL_SESSIONS: usize = 16;
const MAX_INPUT_BYTES: usize = 16 * 1024;
const INPUT_QUEUE: usize = 16;

pub(crate) type InputCheck = Arc<dyn Fn() -> bool + Send + Sync>;

enum Input {
    Write(Vec<u8>),
    Resize { cols: u16, rows: u16 },
}

struct QueuedInput {
    operation: Input,
    check: Option<InputCheck>,
}

// Count worker groups, not just registry entries. A blocked writer/reader
// retains its slot after close, preventing unbounded replacement threads.
struct WorkerSlot(Arc<AtomicUsize>);
impl WorkerSlot {
    fn reserve(count: &Arc<AtomicUsize>) -> Result<Arc<Self>> {
        count.fetch_update(Ordering::AcqRel, Ordering::Acquire,
            |n| (n < MAX_LOCAL_SESSIONS).then_some(n + 1))
            .map_err(|_| anyhow!("Local PTY worker capacity reached"))?;
        Ok(Arc::new(Self(count.clone())))
    }
}
impl Drop for WorkerSlot {
    fn drop(&mut self) { self.0.fetch_sub(1, Ordering::AcqRel); }
}

struct WorkerExit(Arc<AtomicBool>);
impl Drop for WorkerExit {
    fn drop(&mut self) { self.0.store(false, Ordering::Release); }
}

fn run_input(rx: Receiver<QueuedInput>, alive: &AtomicBool,
    mut apply: impl FnMut(Input) -> Result<()>) {
    while alive.load(Ordering::Acquire) {
        let item = match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(item) => item,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if !alive.load(Ordering::Acquire) { break; }
        if item.check.is_some_and(|check| !check()) { continue; }
        if !alive.load(Ordering::Acquire) { break; }
        if apply(item.operation).is_err() { break; }
    }
}

fn enqueue(sender: &SyncSender<QueuedInput>, alive: &AtomicBool,
    operation: Input, check: Option<InputCheck>) -> Result<()> {
    if !alive.load(Ordering::Acquire) { bail!("Local terminal is closed"); }
    match sender.try_send(QueuedInput { operation, check }) {
        Ok(()) => Ok(()),
        Err(TrySendError::Full(_)) => bail!("Local PTY input queue is full"),
        Err(TrySendError::Disconnected(_)) => bail!("Local PTY input worker stopped"),
    }
}

pub struct Terminal {
    input: SyncSender<QueuedInput>,
    alive: Arc<AtomicBool>,
    _worker_slot: Arc<WorkerSlot>,
    pub output: broadcast::Sender<Vec<u8>>,
    replay: Arc<Mutex<VecDeque<u8>>>,
    detached: DetachedClock,
}

impl Terminal {
    fn spawn(slot: Arc<WorkerSlot>) -> Result<Arc<Self>> {
        let system = native_pty_system();
        let pair = system.openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        let mut command = CommandBuilder::new_default_prog();
        command.env("TERM", "xterm-256color");
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let alive = Arc::new(AtomicBool::new(true));
        // Start the supervisor before spawning the child, so failure to
        // create the supervisor cannot leave a running unsupervised shell.
        let (child_tx, child_rx) = mpsc::sync_channel::<Box<dyn Child + Send + Sync>>(1);
        let child_alive = alive.clone();
        let child_slot = slot.clone();
        std::thread::Builder::new().name("winkterm-pty-child".into()).spawn(move || {
            let _slot = child_slot;
            let _exit = WorkerExit(child_alive.clone());
            if let Ok(child) = child_rx.recv() {
                supervise_child(child, &child_alive);
            }
        })?;
        let child = pair.slave.spawn_command(command)?;
        drop(pair.slave);
        if let Err(error) = child_tx.send(child) {
            // Exceptional fallback on the blocking creation worker only.
            let mut child = error.0;
            let _ = child.kill();
            let _ = child.wait();
            bail!("Local PTY child supervisor unavailable");
        }

        let (output, _) = broadcast::channel::<Vec<u8>>(128);
        let replay = Arc::new(Mutex::new(VecDeque::new()));
        let (input, rx) = mpsc::sync_channel(INPUT_QUEUE);
        let session = Arc::new(Self {
            input, alive: alive.clone(), _worker_slot: slot.clone(),
            output: output.clone(),
            replay: replay.clone(),
            detached: DetachedClock::default(),
        });

        let master = pair.master;
        let input_alive = alive.clone();
        let input_slot = slot.clone();
        std::thread::Builder::new()
            .name("winkterm-pty-input".to_owned())
            .spawn(move || {
                let _slot = input_slot;
                let _exit = WorkerExit(input_alive.clone());
                run_input(rx, &input_alive, |operation| {
                    match operation {
                        Input::Write(bytes) => {
                            writer.write_all(&bytes)?;
                            writer.flush()?;
                        }
                        Input::Resize { cols, rows } => master.resize(PtySize {
                            rows, cols, pixel_width: 0, pixel_height: 0,
                        })?,
                    }
                    Ok(())
                });
            })?;

        std::thread::Builder::new()
            .name("winkterm-pty-read".to_owned())
            .spawn(move || {
                let _slot = slot;
                let _exit = WorkerExit(alive);
                let mut buffer = [0u8; 4096];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let chunk = buffer[..n].to_vec();
                            if let Ok(mut history) = replay.lock() {
                                history.extend(chunk.iter().copied());
                                while history.len() > MAX_REPLAY_BYTES {
                                    history.pop_front();
                                }
                            }
                            let _ = output.send(chunk);
                        }
                    }
                }
            })?;

        Ok(session)
    }

    pub fn write(&self, data: &[u8]) -> Result<()> {
        self.write_checked(data, None)
    }

    pub(crate) fn write_checked(&self, data: &[u8], check: Option<InputCheck>) -> Result<()> {
        if data.len() > MAX_INPUT_BYTES { bail!("Local PTY input exceeds limit"); }
        enqueue(&self.input, &self.alive, Input::Write(data.to_vec()), check)
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        self.resize_checked(cols, rows, None)
    }

    pub(crate) fn resize_checked(&self, cols: u16, rows: u16, check: Option<InputCheck>) -> Result<()> {
        if !(20..=500).contains(&cols) || !(5..=200).contains(&rows) {
            bail!("Terminal dimensions outside safe bounds");
        }
        enqueue(&self.input, &self.alive, Input::Resize { cols, rows }, check)
    }

    pub fn replay(&self) -> Vec<u8> {
        self.replay
            .lock()
            .map(|history| history.iter().copied().collect())
            .unwrap_or_default()
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    fn stop(&self) {
        // Never kill or wait on the caller (including Drop on Tokio).
        self.alive.store(false, Ordering::Release);
    }
}

impl Drop for Terminal {
    fn drop(&mut self) { self.stop(); }
}

// Only the dedicated supervisor owns and polls/reaps the child. A failed
// kill or wait retains capacity; do not abandon a potentially live child.
fn supervise_child(mut child: Box<dyn Child + Send + Sync>, alive: &AtomicBool) {
    let interval = std::time::Duration::from_millis(100);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {},
            Err(_) => alive.store(false, Ordering::Release),
        }
        if !alive.load(Ordering::Acquire) && child.kill().is_ok() && child.wait().is_ok() {
            break;
        }
        std::thread::sleep(interval);
    }
    alive.store(false, Ordering::Release);
}

enum LocalSlot {
    Creating(uuid::Uuid),
    Ready(Arc<Terminal>),
}

#[derive(Default)]
pub struct Sessions {
    // The HTTP service serializes cross-registry ID admission here.
    // Never hold this mutex across OS operations or an await.
    namespace: Mutex<()>,
    sessions: Mutex<HashMap<String, LocalSlot>>,
    workers: Arc<AtomicUsize>,
}

struct Creation<'a> {
    registry: &'a Sessions,
    id: &'a str,
    nonce: uuid::Uuid,
}

impl Drop for Creation<'_> {
    fn drop(&mut self) {
        if let Ok(mut slots) = self.registry.sessions.lock() {
            if matches!(slots.get(self.id), Some(LocalSlot::Creating(nonce)) if *nonce == self.nonce) {
                slots.remove(self.id);
            }
        }
    }
}

impl Sessions {
    pub(crate) fn lock_namespace(&self) -> Result<std::sync::MutexGuard<'_, ()>> {
        self.namespace.lock().map_err(|_| anyhow!("Terminal namespace poisoned"))
    }

    #[cfg(test)]
    pub(crate) fn reserve_remote(&self, remote: &crate::ssh_terminal::RemoteSessions,
        id: &str, connection_id: &str, owner: &str) -> Result<()> {
        self.reserve_remote_bound(remote, id, connection_id, owner, None)
    }

    pub(crate) fn reserve_remote_bound(&self, remote: &crate::ssh_terminal::RemoteSessions,
        id: &str, connection_id: &str, owner: &str, digest: Option<[u8; 32]>) -> Result<()> {
        let _namespace = self.lock_namespace()?;
        // Even a dead local entry owns its ID until removed. This avoids
        // ambiguous routing while the reaper is reclaiming the old shell.
        if self.sessions.lock().map_err(|_| anyhow!("Sessions poisoned"))?.contains_key(id) {
            bail!("Session ID already used by local PTY");
        }
        remote.reserve_bound(id, connection_id, owner, digest)
    }

    pub fn contains_id(&self, id: &str) -> bool {
        self.sessions.lock().is_ok_and(|sessions| match sessions.get(id) {
            Some(LocalSlot::Creating(_)) => true,
            Some(LocalSlot::Ready(terminal)) => terminal.is_alive(),
            None => false,
        })
    }

    /// Read an existing live PTY without creating or touching it.
    pub(crate) fn get_existing(&self, id: &str) -> Option<Arc<Terminal>> {
        self.sessions.lock().ok().and_then(|slots| match slots.get(id) {
            Some(LocalSlot::Ready(terminal)) if terminal.is_alive() => Some(terminal.clone()),
            _ => None,
        })
    }

    pub fn get_or_create(&self, id: &str) -> Result<Arc<Terminal>> {
        self.get_or_create_checked(id, &|| true)
    }

    pub(crate) fn get_or_create_checked(&self, id: &str, check: &dyn Fn() -> bool) -> Result<Arc<Terminal>> {
        self.get_or_create_guarded(id, check, &|| true)
    }

    pub(crate) fn get_or_create_guarded(&self, id: &str, check: &dyn Fn() -> bool,
        namespace_available: &dyn Fn() -> bool) -> Result<Arc<Terminal>> {
        if !valid_session_id(id) { bail!("Invalid terminal session id"); }
        if !check() { bail!("Local terminal creation authorization expired"); }
        let (creation, worker) = {
            let _namespace = self.lock_namespace()?;
            if !namespace_available() { bail!("Session ID already used by SSH"); }
            let mut sessions = self.sessions.lock().map_err(|_| anyhow!("Sessions poisoned"))?;
            match sessions.get(id) {
                Some(LocalSlot::Ready(session)) if session.is_alive() => {
                    session.detached.touch();
                    return Ok(session.clone());
                }
                Some(LocalSlot::Creating(_)) => bail!("Local terminal creation already in progress"),
                _ => {}
            }
            if let Some(LocalSlot::Ready(dead)) = sessions.remove(id) { dead.stop(); }
            if sessions.len() >= MAX_LOCAL_SESSIONS {
                bail!("Maximum number of terminal sessions reached");
            }
            let worker = WorkerSlot::reserve(&self.workers)?;
            let nonce = uuid::Uuid::new_v4();
            sessions.insert(id.to_owned(), LocalSlot::Creating(nonce));
            (Creation { registry: self, id, nonce }, worker)
        };
        // OS process creation and authorization checks never hold the
        // registry mutex. Closing a pending slot prevents publication.
        if !check() { bail!("Local terminal creation authorization expired"); }
        let session = Terminal::spawn(worker)?;
        if !check() || !session.is_alive() { bail!("Local terminal creation cancelled or exited"); }
        let mut sessions = self.sessions.lock().map_err(|_| anyhow!("Sessions poisoned"))?;
        if !matches!(sessions.get(id), Some(LocalSlot::Creating(nonce)) if *nonce == creation.nonce) {
            bail!("Local terminal creation was cancelled");
        }
        sessions.insert(id.to_owned(), LocalSlot::Ready(session.clone()));
        Ok(session)
    }

    pub fn list_ids(&self) -> Result<Vec<String>> {
        let sessions = self.sessions.lock().map_err(|_| anyhow!("Sessions poisoned"))?;
        Ok(sessions.iter().filter_map(|(id, slot)| match slot {
            LocalSlot::Ready(terminal) if terminal.is_alive() => Some(id.clone()),
            _ => None,
        }).collect())
    }

    /// Remove dead or detached-idle PTYs under the registry mutex, then
    /// signal supervisors outside it. Never evict a held live session.
    pub fn reap(&self) -> Result<usize> {
        self.reap_at(Instant::now())
    }

    fn reap_at(&self, now: Instant) -> Result<usize> {
        let removed = {
            let mut sessions = self.sessions.lock().map_err(|_| anyhow!("Sessions poisoned"))?;
            let mut removed = Vec::new();
            sessions.retain(|_, slot| match slot {
                LocalSlot::Creating(_) => true,
                LocalSlot::Ready(session) => {
                    let keep = session.is_alive() && !session.detached.observe(now, Arc::strong_count(session) > 1);
                    if !keep { removed.push(session.clone()); }
                    keep
                }
            });
            removed
        };
        for terminal in &removed { terminal.stop(); }
        Ok(removed.len())
    }

    pub fn close(&self, id: &str) -> Result<bool> {
        let session = self.sessions.lock().map_err(|_| anyhow!("Sessions poisoned"))?.remove(id);
        match session {
            Some(LocalSlot::Ready(session)) => { session.stop(); Ok(true) }
            Some(LocalSlot::Creating(_)) => Ok(true),
            None => Ok(false),
        }
    }
}

impl Drop for Sessions {
    fn drop(&mut self) {
        if let Ok(sessions) = self.sessions.lock() {
            for slot in sessions.values() {
                if let LocalSlot::Ready(session) = slot { session.stop(); }
            }
        }
    }
}

pub fn valid_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

#[derive(Debug, PartialEq, Eq)]
pub enum ClientInput<'a> {
    Resize { rows: u16, cols: u16 },
    Ignore,
    Data(&'a str),
}

/// Recognize WinkTerm's raw xterm wire protocol.
/// Crucially, screen snapshots are metadata, never shell input.
pub fn parse_input(data: &str) -> ClientInput<'_> {
    if let Some(part) = data.strip_prefix("\x1b[8;").and_then(|s| s.strip_suffix('t')) {
        let mut parts = part.split(';');
        let dimensions = parts
            .next().and_then(|r| r.parse::<u16>().ok())
            .zip(parts.next().and_then(|c| c.parse::<u16>().ok()));
        return match dimensions {
            Some((rows, cols)) if parts.next().is_none() => ClientInput::Resize { rows, cols },
            _ => ClientInput::Ignore,
        };
    }
    if data.starts_with("\x1b[?9999;screen;") && data.ends_with('h')
        || data == "\x1b[?9999;activateh"
    {
        return ClientInput::Ignore;
    }
    ClientInput::Data(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_controls_are_not_executed_as_commands() {
        assert_eq!(parse_input("\x1b[8;30;120t"), ClientInput::Resize { rows: 30, cols: 120 });
        assert_eq!(parse_input("\x1b[?9999;screen;xyz%20h"), ClientInput::Ignore);
        assert_eq!(parse_input("\x1b[?9999;activateh"), ClientInput::Ignore);
        assert_eq!(parse_input("echo hi\r"), ClientInput::Data("echo hi\r"));
    }

    #[test]
    fn session_ids_do_not_contain_paths() {
        assert!(valid_session_id("session-123_ab"));
        assert!(!valid_session_id("../etc/passwd"));
        assert!(!valid_session_id(""));
    }

    #[cfg(unix)]
    #[test]
    fn real_local_pty_is_preserved_while_held_and_reaped_when_detached() {
        use crate::session_lifecycle::DETACHED_GRACE;
        let sessions = Sessions::default();
        let terminal = sessions.get_or_create("fixture-local").unwrap();
        let now = Instant::now();
        assert!(terminal.is_alive());
        assert_eq!(sessions.reap_at(now + DETACHED_GRACE).unwrap(), 0);
        drop(terminal);
        assert_eq!(sessions.reap_at(now + DETACHED_GRACE * 2).unwrap(), 1);
        assert!(!sessions.contains_id("fixture-local"));
    }

    #[test]
    fn input_queue_is_bounded_and_revoked_commands_are_skipped() {
        let alive = AtomicBool::new(true);
        let (tx, rx) = mpsc::sync_channel(INPUT_QUEUE);
        let allowed = Arc::new(AtomicBool::new(true));
        let check: InputCheck = {
            let allowed = allowed.clone();
            Arc::new(move || allowed.load(Ordering::Acquire))
        };
        for _ in 0..INPUT_QUEUE {
            enqueue(&tx, &alive, Input::Write(vec![0; MAX_INPUT_BYTES]), Some(check.clone())).unwrap();
        }
        assert!(enqueue(&tx, &alive, Input::Resize { cols: 80, rows: 24 }, None).is_err());
        allowed.store(false, Ordering::Release);
        drop(tx);
        run_input(rx, &alive, |_| panic!("Revoked queued input must not execute"));
        let (tx, rx) = mpsc::sync_channel(2);
        enqueue(&tx, &alive, Input::Write(b"first".to_vec()), None).unwrap();
        enqueue(&tx, &alive, Input::Resize { cols: 90, rows: 30 }, None).unwrap();
        drop(tx);
        let mut seen = Vec::new();
        run_input(rx, &alive, |operation| {
            match operation {
                Input::Write(bytes) => seen.push(String::from_utf8(bytes).unwrap()),
                Input::Resize { cols, rows } => seen.push(format!("{cols}x{rows}")),
            }
            Ok(())
        });
        assert_eq!(seen, ["first", "90x30"]);
    }

    #[test]
    fn worker_capacity_is_not_released_until_all_handles_exit() {
        let count = Arc::new(AtomicUsize::new(0));
        let mut slots = Vec::new();
        for _ in 0..MAX_LOCAL_SESSIONS { slots.push(WorkerSlot::reserve(&count).unwrap()); }
        let held = slots[0].clone();
        drop(slots.remove(0));
        assert!(WorkerSlot::reserve(&count).is_err());
        drop(held);
        assert!(WorkerSlot::reserve(&count).is_ok());
        drop(slots);
        assert_eq!(count.load(Ordering::Acquire), 0);
    }

    #[test]
    fn creation_guard_cannot_remove_a_newer_slot() {
        let registry = Sessions::default();
        let first = uuid::Uuid::new_v4();
        let second = uuid::Uuid::new_v4();
        registry.sessions.lock().unwrap().insert("pending".into(), LocalSlot::Creating(first));
        let guard = Creation { registry: &registry, id: "pending", nonce: first };
        assert!(registry.contains_id("pending"));
        assert!(registry.list_ids().unwrap().is_empty());
        assert!(registry.get_or_create("pending").is_err());
        assert!(registry.close("pending").unwrap());
        registry.sessions.lock().unwrap().insert("pending".into(), LocalSlot::Creating(second));
        drop(guard);
        assert!(registry.contains_id("pending"));
        assert_eq!(registry.reap().unwrap(), 0);
        drop(Creation { registry: &registry, id: "pending", nonce: second });
        assert!(!registry.contains_id("pending"));
    }

    #[cfg(unix)]
    #[test]
    fn cancelled_creation_is_not_published_and_supervisor_reclaims_child() {
        let registry = Sessions::default();
        let calls = AtomicUsize::new(0);
        // Deny the post-spawn check, after the child and workers exist.
        let result = registry.get_or_create_checked("cancelled", &|| calls.fetch_add(1, Ordering::AcqRel) < 2);
        assert!(result.is_err());
        assert!(!registry.contains_id("cancelled"));
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while registry.workers.load(Ordering::Acquire) != 0 {
            assert!(Instant::now() < deadline, "Local PTY workers did not exit");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn remote_reservation_prevents_local_creation_without_spawning() {
        let local = Sessions::default();
        let remote = crate::ssh_terminal::RemoteSessions::default();
        local.reserve_remote(&remote, "shared", "conn-one", "alice").unwrap();
        assert!(local.get_or_create_guarded("shared", &|| true, &|| !remote.has_id("shared")).is_err());
        assert!(!local.contains_id("shared"));
        assert_eq!(local.workers.load(Ordering::Acquire), 0);
        assert!(remote.close_with_connection_id("shared", "conn-one"));
    }

    #[cfg(unix)]
    #[test]
    fn local_pending_reservation_excludes_remote_and_does_not_hold_namespace() {
        let local = Arc::new(Sessions::default());
        let remote = Arc::new(crate::ssh_terminal::RemoteSessions::default());
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel();
        let worker = {
            let local = local.clone();
            let remote = remote.clone();
            std::thread::spawn(move || {
                let calls = AtomicUsize::new(0);
                local.get_or_create_guarded("shared", &|| {
                    if calls.fetch_add(1, Ordering::AcqRel) == 1 {
                        ready_tx.send(()).unwrap();
                        // Pause after reservation but before OS process creation.
                        let _ = resume_rx.recv_timeout(std::time::Duration::from_secs(5));
                        return false;
                    }
                    true
                }, &|| !remote.has_id("shared")).is_err()
            })
        };
        ready_rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(local.contains_id("shared"));
        assert!(local.reserve_remote(&remote, "shared", "conn-one", "alice").is_err());
        // Unrelated IDs must not be blocked by a pending spawn.
        local.reserve_remote(&remote, "other", "conn-two", "alice").unwrap();
        assert!(local.close("shared").unwrap());
        local.reserve_remote(&remote, "shared", "conn-three", "alice").unwrap();
        resume_tx.send(()).unwrap();
        assert!(worker.join().unwrap());
        assert!(remote.has_id("shared"));
        assert!(!local.contains_id("shared"));
    }
}
