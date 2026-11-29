//! Isolated SSH actor. libssh2 performs blocking handshakes in a dedicated worker,
//! then the authenticated shell is polled in nonblocking mode.
//! No SSH credential is stored in the registry or database.

use crate::{
    ssh::{SshCredential, SshTarget, VerifiedSshSession},
    storage::Store,
    terminal::valid_session_id,
    session_lifecycle::DetachedClock,
};
use anyhow::{anyhow, bail, Result};
use std::{
    collections::{HashMap, VecDeque},
    io::{ErrorKind, Read, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tokio::sync::broadcast;
use zeroize::Zeroizing;

const MAX_SSH_SESSIONS: usize = 8;
/// Applies to both connecting and active PTYs; prevents one account
/// from exhausting every shared remote-session slot.
const MAX_SSH_SESSIONS_PER_OWNER: usize = 3;
const MAX_REPLAY_BYTES: usize = 256 * 1024;
const MAX_INPUT_BYTES: usize = 16 * 1024;
const MAX_PENDING_WRITE: usize = 256 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(12);

enum Command {
    Input(Vec<u8>),
    Resize { cols: u16, rows: u16 },
    Stop,
}

/// No passwords, key material or outbound SSH socket are held by this handle.
pub struct RemoteTerminal {
    pub connection_id: String,
    controls: SyncSender<Command>,
    output: broadcast::Sender<Vec<u8>>,
    replay: Arc<Mutex<VecDeque<u8>>>,
    alive: Arc<AtomicBool>,
    detached: DetachedClock,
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
        validate_dimensions(cols, rows)?;
        credential.validate()?;
        // Only authenticate after comparing a fresh SSH host key against its pin.
        let ssh = VerifiedSshSession::connect(target, &store)?;
        ssh.authenticate(&username, &credential)?;
        drop(credential);
        let channel = ssh.open_shell(cols, rows)?;
        ssh.set_nonblocking();

        let (controls, receiver) = mpsc::sync_channel(128);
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
        });
        thread::Builder::new().name("winkterm-ssh-actor".into()).spawn(move || {
            run_actor(ssh, channel, receiver, output, replay, alive);
        })?;
        Ok(handle)
    }

    pub fn write(&self, data: &[u8]) -> Result<()> {
        if data.len() > MAX_INPUT_BYTES {
            bail!("SSH input message exceeds limit");
        }
        self.send(Command::Input(data.to_vec()))
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        validate_dimensions(cols, rows)?;
        self.send(Command::Resize { cols, rows })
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
        let _ = self.controls.try_send(Command::Stop);
        // When the bounded queue is full, the actor still observes alive=false.
    }

    fn send(&self, command: Command) -> Result<()> {
        if !self.is_alive() {
            bail!("SSH session is closed");
        }
        match self.controls.try_send(command) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => bail!("SSH input queue is full"),
            Err(TrySendError::Disconnected(_)) => bail!("SSH worker has terminated"),
        }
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

fn process_command(
    command: Command,
    pending: &mut VecDeque<u8>,
    resize: &mut Option<(u16, u16)>,
) -> Result<bool> {
    match command {
        Command::Stop => Ok(false),
        Command::Resize { cols, rows } => {
            *resize = Some((cols, rows));
            Ok(true)
        }
        Command::Input(bytes) => {
            if pending.len() + bytes.len() > MAX_PENDING_WRITE {
                bail!("SSH pending input exceeded the per-session limit");
            }
            pending.extend(bytes);
            Ok(true)
        }
    }
}

fn run_actor(
    _session: VerifiedSshSession,
    mut channel: ssh2::Channel,
    rx: Receiver<Command>,
    output: broadcast::Sender<Vec<u8>>,
    replay: Arc<Mutex<VecDeque<u8>>>,
    alive: Arc<AtomicBool>,
) {
    let mut write_buffer = VecDeque::<u8>::new();
    let mut pending_resize = None;
    let mut scratch = [0u8; 4096];
    while alive.load(Ordering::Acquire) {
        let mut should_stop = false;
        // Never allow a sustained flood of commands to starve remote output.
        for _ in 0..64 {
            match rx.try_recv() {
                Ok(command) => match process_command(command, &mut write_buffer, &mut pending_resize) {
                    Ok(true) => {}
                    Ok(false) | Err(_) => { should_stop = true; break; }
                },
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => { should_stop = true; break; }
            }
        }
        if should_stop || !alive.load(Ordering::Acquire) {
            break;
        }

        if let Some((cols, rows)) = pending_resize {
            match channel.request_pty_size(cols.into(), rows.into(), None, None) {
                Ok(()) => pending_resize = None,
                Err(err) if err.code() == ssh2::ErrorCode::Session(-37) => {}
                Err(_) => break,
            }
        }

        if !write_buffer.is_empty() {
            let (front, _) = write_buffer.as_slices();
            let limit = front.len().min(4096);
            match channel.write(&front[..limit]) {
                Ok(n) if n > 0 => { write_buffer.drain(..n); }
                Ok(_) => {}
                Err(err) if err.kind() == ErrorKind::WouldBlock => {}
                Err(_) => break,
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
    // Drop the session/channel without waiting indefinitely for remote close.
}

enum Slot {
    Connecting { connection_id: String, owner_id: String },
    Ready { terminal: Arc<RemoteTerminal>, owner_id: String },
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
}

impl RemoteSessions {
    pub fn reserve(&self, id: &str, connection_id: &str) -> Result<()> {
        self.reserve_owned(id, connection_id, "legacy-admin")
    }

    pub fn reserve_owned(&self, id: &str, connection_id: &str, owner_id: &str) -> Result<()> {
        if !valid_session_id(id) || !valid_session_id(connection_id)
            || owner_id.is_empty() || owner_id.len() > 64
        {
            bail!("Invalid SSH session or connection ID");
        }
        let mut slots = self.slots.lock().map_err(|_| anyhow!("SSH registry poisoned"))?;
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
        slots.insert(id.to_owned(), Slot::Connecting { connection_id: connection_id.to_owned(), owner_id: owner_id.to_owned() });
        Ok(())
    }

    pub fn finish(&self, id: &str, terminal: Arc<RemoteTerminal>) -> Result<()> {
        let mut slots = self.slots.lock().map_err(|_| anyhow!("SSH registry poisoned"))?;
        // A previous slow SSH connect must not occupy a newer reservation
        // that happens to reuse the same externally supplied session ID.
        let owner_id = match slots.get(id) {
            Some(Slot::Connecting { connection_id, owner_id })
                if connection_id == &terminal.connection_id => Some(owner_id.clone()),
            _ => None,
        };
        if let Some(owner_id) = owner_id {
            terminal.detached.touch();
            slots.insert(id.to_owned(), Slot::Ready { terminal, owner_id });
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
            Some(Slot::Ready { terminal, owner_id })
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
            Slot::Ready { terminal, owner_id } if terminal.is_alive() && (admin || owner_id == principal) =>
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
        let removed = {
            let mut slots = self.slots.lock()
                .map_err(|_| anyhow!("SSH registry poisoned"))?;
            let mut terminals = Vec::new();
            let mut removed_count = 0;
            slots.retain(|_, slot| {
                if slot.owner_id() == owner {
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
        let (controls, _rx) = mpsc::sync_channel(2);
        let (output, _) = broadcast::channel(2);
        let alive = Arc::new(AtomicBool::new(true));
        let old = Arc::new(RemoteTerminal {
            connection_id: "old-conn".to_owned(),
            controls,
            output,
            replay: Arc::new(Mutex::new(VecDeque::new())),
            alive: alive.clone(),
            detached: DetachedClock::default(),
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
        let mut queue = VecDeque::new();
        let mut resize = None;
        assert!(process_command(Command::Input(vec![0; MAX_PENDING_WRITE]), &mut queue, &mut resize).unwrap());
        assert!(process_command(Command::Input(vec![1]), &mut queue, &mut resize).is_err());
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
        let (controls, _rx) = mpsc::sync_channel(2);
        let (output, _) = broadcast::channel(2);
        let alive = Arc::new(AtomicBool::new(true));
        let terminal = Arc::new(RemoteTerminal {
            connection_id: "cap-alice".to_owned(),
            controls,
            output,
            replay: Arc::new(Mutex::new(VecDeque::new())),
            alive: alive.clone(),
            detached: DetachedClock::default(),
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
        let (controls, _) = mpsc::sync_channel(2);
        let (output, _) = broadcast::channel(2);
        Arc::new(RemoteTerminal {
            connection_id: id.into(), controls, output,
            replay: Arc::new(Mutex::new(VecDeque::new())),
            alive: Arc::new(AtomicBool::new(true)),
            detached: DetachedClock::default(),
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
