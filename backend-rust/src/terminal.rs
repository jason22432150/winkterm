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
    sync::{Arc, Mutex, atomic::{AtomicBool, AtomicUsize, Ordering}, mpsc, Condvar},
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

// All existing callers are interactive users, including checked WebSocket
// writes. Do not infer Agent authority from the presence of a check.
#[derive(Default)]
struct LocalInputState {
    coordinator: input_coordinator::Coordinator,
    checks: HashMap<uuid::Uuid, InputCheck>,
}

#[derive(Default)]
struct LocalInputQueue {
    state: Mutex<LocalInputState>,
    ready: Condvar,
}

impl LocalInputQueue {
    fn close(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.coordinator.close();
            state.checks.clear();
        }
        self.ready.notify_all();
    }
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

fn run_input(queue: &LocalInputQueue, alive: &AtomicBool,
    mut apply: impl FnMut(Input) -> Result<()>) {
    use input_coordinator::{Operation, Outcome};
    while alive.load(Ordering::Acquire) {
        let (item, check) = {
            let Ok(mut state) = queue.state.lock() else { break };
            if !alive.load(Ordering::Acquire) { break; }
            if let Some(item) = state.coordinator.take_next() {
                let check = state.checks.remove(&item.id());
                (item, check)
            } else {
                if state.coordinator.state() != input_coordinator::State::Open { break; }
                if queue.ready.wait_timeout(state, std::time::Duration::from_millis(100)).is_err() {
                    break;
                }
                continue;
            }
        };
        // Neither authorization callbacks nor native I/O hold the queue lock.
        let outcome = if !alive.load(Ordering::Acquire)
            || check.is_some_and(|check| !check())
            || !alive.load(Ordering::Acquire) {
            Outcome::RejectedBeforeIo
        } else {
            let operation = match item.operation() {
                Operation::Write(bytes) => Input::Write(bytes.clone()),
                Operation::Resize { cols, rows } => Input::Resize { cols: *cols, rows: *rows },
            };
            if apply(operation).is_ok() { Outcome::Completed } else { Outcome::UnknownAfterIo }
        };
        let Ok(mut state) = queue.state.lock() else { break };
        match state.coordinator.finish(item.id(), outcome) {
            Ok(dropped) => {
                for id in dropped { state.checks.remove(&id); }
            }
            Err(_) => break,
        }
        if outcome == Outcome::UnknownAfterIo {
            alive.store(false, Ordering::Release);
            break;
        }
    }
    alive.store(false, Ordering::Release);
    queue.close();
}

fn enqueue(queue: &LocalInputQueue, alive: &AtomicBool,
    operation: Input, check: Option<InputCheck>) -> Result<()> {
    use input_coordinator::Source;
    let mut state = queue.state.lock().map_err(|_| anyhow!("Local PTY input queue poisoned"))?;
    if !alive.load(Ordering::Acquire) { bail!("Local terminal is closed"); }
    let admission = match operation {
        // Preserve the historical empty-input no-op.
        Input::Write(bytes) if bytes.is_empty() => return Ok(()),
        Input::Write(bytes) => state.coordinator.submit_write(Source::User, &bytes),
        Input::Resize { cols, rows } => state.coordinator.submit_resize(cols, rows),
    }.map_err(|error| anyhow!("Local PTY input rejected: {:?}", error))?;
    for id in admission.cancelled_agents { state.checks.remove(&id); }
    if let Some(check) = check { state.checks.insert(admission.id, check); }
    drop(state);
    queue.ready.notify_one();
    Ok(())
}

// Keep tracked admission on the existing interactive path. A check is
// mandatory; this helper does not grant Agent authority.
#[cfg(test)]
fn enqueue_tracked_user(queue: &LocalInputQueue, alive: &AtomicBool,
    bytes: &[u8], check: InputCheck) -> Result<input_coordinator::Receipt> {
    use input_coordinator::Source;
    let mut state = queue.state.lock().map_err(|_| anyhow!("Local PTY input queue poisoned"))?;
    if !alive.load(Ordering::Acquire) { bail!("Local terminal is closed"); }
    let (admission, receipt) = state.coordinator.submit_tracked_write(Source::User, bytes)
        .map_err(|error| anyhow!("Local PTY input rejected: {:?}", error))?;
    for id in admission.cancelled_agents { state.checks.remove(&id); }
    state.checks.insert(admission.id, check);
    drop(state);
    queue.ready.notify_one();
    Ok(receipt)
}

// Do not hand a newly opened interactive shell the daemon's API, vault,
// RBAC or model-provider credentials automatically. This is environment
// hygiene, not an OS sandbox: a trusted administrator shell may still access
// files/processes that the current OS account can read.
fn service_env_key(key: &std::ffi::OsStr) -> bool {
    let key = key.to_string_lossy().to_ascii_uppercase();
    key.starts_with("WINKTERM_") || matches!(key.as_str(),
        "OPENAI_API_KEY" | "ANTHROPIC_API_KEY" | "AZURE_OPENAI_API_KEY" |
        "OLLAMA_API_KEY" | "OPENROUTER_API_KEY" | "MINIMAX_API_KEY" |
        "GEMINI_API_KEY" | "GOOGLE_API_KEY" | "XAI_API_KEY" |
        "DEEPSEEK_API_KEY" | "MISTRAL_API_KEY")
}
fn strip_service_pty_env(command: &mut CommandBuilder) {
    // The process environment may contain non-Unicode values; also inspect
    // the builder's actual inherited environment for native-platform entries.
    let mut keys: Vec<std::ffi::OsString> = std::env::vars_os()
        .map(|(key, _)| key).filter(|key| service_env_key(key)).collect();
    keys.extend(command.iter_full_env_as_str()
        .filter(|(key, _)| service_env_key(std::ffi::OsStr::new(key)))
        .map(|(key, _)| std::ffi::OsString::from(key)));
    for key in keys { command.env_remove(key); }
}

// Win32 CMD treats the verbatim drive prefix emitted by Rust canonicalize
// as UNC, then silently changes to C:\Windows. Only normalize ordinary
// drive-qualified paths, never UNC/device namespace paths.
#[cfg(any(windows,test))]
fn windows_drive_display(raw: &str) -> Option<&str> {
    let display = raw.strip_prefix(r"\\?\").unwrap_or(raw);
    (display.len() <= 4096
        && display.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && display.as_bytes().get(1..3) == Some(&b":\\"[..])
        && !display.chars().any(char::is_control)).then_some(display)
}

// Verify the non-verbatim spelling resolves to the very same target.
// Some verbatim paths (e.g. trailing dots) cannot safely be converted.
#[cfg(windows)]
pub(crate) fn windows_local_path(path: &std::path::Path) -> Option<String> {
    let canonical = path.canonicalize().ok()?;
    let display = windows_drive_display(canonical.to_str()?)?;
    (std::path::Path::new(display).canonicalize().ok()? == canonical).then(|| display.to_owned())
}

#[cfg(windows)]
fn set_interactive_cwd(command: &mut CommandBuilder, desktop_private_home: Option<&std::ffi::OsStr>) -> Result<()> {
    // portable-pty loads Windows registry environment after inheriting the
    // sidecar. It can replace HOME/USERPROFILE and inject personal profile
    // aliases. Keep the isolated desktop home, not those registry values.
    if let Some(home)=desktop_private_home {
        command.env("HOME",home);
        command.env("USERPROFILE",home);
        for name in ["APPDATA","LOCALAPPDATA","CODEX_HOME","HOMEDRIVE","HOMEPATH"] {
            command.env_remove(name);
        }
    }
    // Normalize only the shell's working-directory spelling, not identity.
    let private = command.get_env("USERPROFILE").map(std::path::PathBuf::from);
    if let Some(path) = private.as_deref().filter(|p| p.is_dir()).and_then(windows_local_path) {
        command.cwd(path);
    } else if desktop_private_home.is_some() {
        bail!("Desktop local terminal requires an ordinary local drive working directory");
    }
    Ok(())
}

pub struct Terminal {
    input: Arc<LocalInputQueue>,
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
        strip_service_pty_env(&mut command);
        #[cfg(windows)]
        {
            let desktop_home=if std::env::var_os("WINKTERM_DESKTOP_READY").is_some(){
                Some(std::env::var_os("USERPROFILE").ok_or_else(||anyhow!("Desktop private home unavailable"))?)
            }else{None};
            set_interactive_cwd(&mut command,desktop_home.as_deref())?;
        }
        command.env("TERM", "xterm-256color");
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let alive = Arc::new(AtomicBool::new(true));
        // Start the supervisor before spawning the child, so failure to
        // create the supervisor cannot leave a running unsupervised shell.
        let (child_tx, child_rx) = mpsc::sync_channel::<Box<dyn Child + Send + Sync>>(1);
        // The supervisor owns the master. Never let a blocked pipe WriteFile
        // keep HPCON open: on old Windows closing HPCON may itself wait for
        // output to drain. The read pump stays independent until actual EOF.
        let master = Arc::new(Mutex::new(pair.master));
        let resize_master = Arc::downgrade(&master);
        let child_alive = alive.clone();
        let child_slot = slot.clone();
        std::thread::Builder::new().name("winkterm-pty-child".into()).spawn(move || {
            let _slot = child_slot;
            let _exit = WorkerExit(child_alive.clone());
            if let Ok(child) = child_rx.recv() {
                supervise_child(child, &child_alive);
            }
            drop(master);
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
        let input = Arc::new(LocalInputQueue::default());
        let input_worker = input.clone();
        let session = Arc::new(Self {
            input, alive: alive.clone(), _worker_slot: slot.clone(),
            output: output.clone(),
            replay: replay.clone(),
            detached: DetachedClock::default(),
        });

        let input_alive = alive.clone();
        let input_slot = slot.clone();
        std::thread::Builder::new()
            .name("winkterm-pty-input".to_owned())
            .spawn(move || {
                let _slot = input_slot;
                let _exit = WorkerExit(input_alive.clone());
                run_input(&input_worker, &input_alive, |operation| {
                    match operation {
                        Input::Write(bytes) => {
                            writer.write_all(&bytes)?;
                            writer.flush()?;
                        }
                        Input::Resize { cols, rows } => {
                            let master = resize_master.upgrade().ok_or_else(|| anyhow!("PTY closed"))?;
                            let guard = master.lock().map_err(|_| anyhow!("PTY resize unavailable"))?;
                            guard.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })?;
                        }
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
        self.input.close();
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
        if !alive.load(Ordering::Acquire) {
            // Avoid an unbounded wait on an uncertain terminate outcome.
            // try_wait above reaps the child and is the only success signal.
            let _ = child.kill();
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
    shutting_down: AtomicBool,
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
        if self.shutting_down.load(Ordering::Acquire) { bail!("Terminal registry is shutting down"); }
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
            if self.shutting_down.load(Ordering::Acquire) { bail!("Terminal registry is shutting down"); }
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

    /// Prevent new admissions and signal all local shells, including
    /// sessions whose browser still owns a reference. Pending reservations
    /// become invalid and their already-reserved worker must drain.
    pub fn shutdown(&self) -> Result<()> {
        let removed = {
            let _namespace = self.lock_namespace()?;
            self.shutting_down.store(true, Ordering::Release);
            let mut sessions = self.sessions.lock().map_err(|_| anyhow!("Sessions poisoned"))?;
            std::mem::take(&mut *sessions)
        };
        for slot in removed.into_values() {
            if let LocalSlot::Ready(terminal) = slot { terminal.stop(); }
        }
        Ok(())
    }

    pub fn active_workers(&self) -> usize { self.workers.load(Ordering::Acquire) }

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

    // No browser attaches and no emulator answers cursor-position queries.
    // The production Sessions API must still accept input and drain on close.
    #[cfg(windows)]
    #[test]
    fn windows_headless_conpty_round_trip_and_shutdown() {
        let sessions = Sessions::default();
        for generation in 0..3 {
            let terminal = sessions.get_or_create("headless-reused").unwrap();
            // The expected contiguous marker only occurs after cmd expansion,
            // not in the echo of the input typed on the PTY.
            let marker = format!("winkterm-pty-{generation}-done");
            terminal.write(b"set wt_lifecycle_suffix=done\r").unwrap();
            terminal.write(format!("echo winkterm-pty-{generation}-%wt_lifecycle_suffix%\r").as_bytes()).unwrap();
            let deadline = Instant::now() + std::time::Duration::from_secs(10);
            while !String::from_utf8_lossy(&terminal.replay()).contains(&marker) {
                assert!(terminal.is_alive(), "default shell exited before completing the headless command");
                assert!(Instant::now() < deadline, "no output from the headless ConPTY shell");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert!(sessions.close("headless-reused").unwrap());
            assert!(!terminal.is_alive());
            drop(terminal);
            let deadline = Instant::now() + std::time::Duration::from_secs(10);
            while sessions.active_workers() != 0 {
                assert!(Instant::now() < deadline, "old ConPTY workers remained after close");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }

    #[test]
    fn windows_drive_display_is_not_unc_or_device_path() {
        assert_eq!(windows_drive_display(r"\\?\C:\Users\Fixture\Home"), Some(r"C:\Users\Fixture\Home"));
        assert_eq!(windows_drive_display(r"D:\"), Some(r"D:\"));
        for raw in [r"\\?\UNC\host\share", r"\\host\share", r"\\.\C:\foo",
            r"\\?\Volume{guid}\", r"C:relative", r"relative\path", "C:\\a\nnewline"] {
            assert_eq!(windows_drive_display(raw), None, "{raw:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn shell_cwd_removes_verbatim_prefix_without_exposing_operator_home() {
        use std::path::Path;
        let root=std::env::temp_dir().join(format!("winkterm-cwd-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let private=root.canonicalize().unwrap();
        let mut command=CommandBuilder::new_default_prog();
        command.env("USERPROFILE",root.join("registry-profile-not-inherited"));
        command.env("HOME",root.join("registry-home-not-inherited"));
        command.env("APPDATA",root.join("registry-appdata-not-inherited"));
        command.env("LOCALAPPDATA",root.join("registry-local-appdata-not-inherited"));
        command.env("CODEX_HOME",root.join("registry-codex-not-inherited"));
        command.env("WINKTERM_DESKTOP_OPERATOR_HOME",root.join("operator-not-inherited"));
        command.env("WINKTERM_DESKTOP_OPERATOR_APP_DATA",root.join("operator-app-data"));
        strip_service_pty_env(&mut command);
        set_interactive_cwd(&mut command,Some(private.as_os_str())).unwrap();
        let cwd=command.get_cwd().unwrap();
        assert!(!cwd.to_string_lossy().starts_with(r"\\?\"));
        assert_eq!(Path::new(cwd).canonicalize().unwrap(),private);
        assert_eq!(command.get_env("HOME").unwrap(),private.as_os_str());
        assert_eq!(command.get_env("USERPROFILE").unwrap(),private.as_os_str());
        assert!(command.get_env("WINKTERM_DESKTOP_OPERATOR_HOME").is_none());
        assert!(command.get_env("WINKTERM_DESKTOP_OPERATOR_APP_DATA").is_none());
        for name in ["APPDATA","LOCALAPPDATA","CODEX_HOME"]{
            assert!(command.get_env(name).is_none());
        }
        std::fs::remove_dir(&root).unwrap();
    }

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
        let queue = LocalInputQueue::default();
        let allowed = Arc::new(AtomicBool::new(true));
        let check: InputCheck = {
            let allowed = allowed.clone();
            Arc::new(move || allowed.load(Ordering::Acquire))
        };
        for _ in 0..INPUT_QUEUE {
            enqueue(&queue, &alive, Input::Write(vec![0; MAX_INPUT_BYTES]), Some(check.clone())).unwrap();
        }
        assert!(enqueue(&queue, &alive, Input::Resize { cols: 80, rows: 24 }, None).is_err());
        allowed.store(false, Ordering::Release);
        // Drain revoked entries, then stop on an authorized sentinel.
        let sentinel_alive = &alive;
        let mut seen = Vec::new();
        // Make space by running the actor concurrently; no timing-based ordering.
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| run_input(&queue, &alive, |operation| {
                match operation {
                    Input::Write(bytes) => seen.push(String::from_utf8(bytes).unwrap()),
                    Input::Resize { .. } => panic!("Unexpected resize"),
                }
                sentinel_alive.store(false, Ordering::Release);
                Ok(())
            }));
            let deadline = Instant::now() + std::time::Duration::from_secs(5);
            while enqueue(&queue, &alive, Input::Write(b"sentinel".to_vec()), None).is_err() {
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
            worker.join().unwrap();
        });
        assert_eq!(seen, ["sentinel"]);
    }

    #[test]
    fn local_actor_orders_operations_and_stops_on_unknown_io() {
        let alive = AtomicBool::new(true);
        let queue = LocalInputQueue::default();
        enqueue(&queue, &alive, Input::Write(b"first".to_vec()), None).unwrap();
        enqueue(&queue, &alive, Input::Resize { cols: 90, rows: 30 }, None).unwrap();
        enqueue(&queue, &alive, Input::Write(b"never".to_vec()), None).unwrap();
        let mut seen = Vec::new();
        run_input(&queue, &alive, |operation| {
            match operation {
                Input::Write(bytes) => {
                    seen.push(String::from_utf8(bytes).unwrap());
                    Ok(())
                }
                Input::Resize { cols, rows } => {
                    seen.push(format!("{cols}x{rows}"));
                    bail!("simulated uncertain native I/O");
                }
            }
        });
        assert_eq!(seen, ["first", "90x30"]);
        assert!(!alive.load(Ordering::Acquire));
        assert!(enqueue(&queue, &alive, Input::Write(b"retry".to_vec()), None).is_err());
        let state = queue.state.lock().unwrap();
        assert_eq!(state.coordinator.outstanding(), 0);
        assert_eq!(state.coordinator.state(), input_coordinator::State::Failed);
        assert!(state.checks.is_empty());
    }

    #[tokio::test]
    async fn local_tracked_input_reports_actual_actor_outcomes() {
        use input_coordinator::InputResult;
        let alive = AtomicBool::new(true);
        let queue = LocalInputQueue::default();
        let denied = enqueue_tracked_user(&queue, &alive, b"denied", Arc::new(|| false)).unwrap();
        let completed = enqueue_tracked_user(&queue, &alive, b"completed", Arc::new(|| true)).unwrap();
        let uncertain = enqueue_tracked_user(&queue, &alive, b"uncertain", Arc::new(|| true)).unwrap();
        let cancelled = enqueue_tracked_user(&queue, &alive, b"cancelled", Arc::new(|| true)).unwrap();
        let mut seen = Vec::new();
        run_input(&queue, &alive, |operation| {
            match operation {
                Input::Write(bytes) => {
                    seen.push(bytes.clone());
                    if bytes == b"uncertain" { bail!("simulated uncertain I/O"); }
                    Ok(())
                }
                Input::Resize { .. } => panic!("unexpected resize"),
            }
        });
        assert_eq!(seen, vec![b"completed".to_vec(), b"uncertain".to_vec()]);
        assert_eq!(denied.result().await, InputResult::RejectedBeforeIo);
        assert_eq!(completed.result().await, InputResult::Completed);
        assert_eq!(uncertain.result().await, InputResult::UnknownAfterIo);
        assert_eq!(cancelled.result().await, InputResult::CancelledBeforeDispatch);
        assert!(queue.state.lock().unwrap().checks.is_empty());
        assert!(enqueue_tracked_user(&queue, &alive, b"retry", Arc::new(|| true)).is_err());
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


/// M3.2d.4e-R05-R01: transport-neutral scheduling state machine for a
/// single terminal actor. This does not grant authorization or perform I/O.
/// Existing Local/SSH actors are deliberately unchanged in this increment.
/// A controller must serialize calls, bind the instance to a live session,
/// retain per-operation authorization, and integrate native teardown before
/// allowing Agent writes. The queue never retries a dispatched operation.
pub mod input_coordinator {
    use super::{INPUT_QUEUE, MAX_INPUT_BYTES};
    use std::collections::{HashMap, VecDeque};
    use tokio::sync::oneshot;
    use uuid::Uuid;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Source {
        User,
        Agent,
    }

    #[derive(Debug, PartialEq, Eq)]
    pub enum Operation {
        Write(Vec<u8>),
        Resize { cols: u16, rows: u16 },
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Error {
        Closed,
        Full,
        InvalidInput,
        NoMatchingDispatch,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum State {
        Open,
        Closing,
        Closed,
        Failed,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Outcome {
        Completed,
        RejectedBeforeIo,
        UnknownAfterIo,
    }

    /// A receipt describes transport input, not the result of a shell command.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum InputResult {
        Completed,
        CancelledBeforeDispatch,
        RejectedBeforeIo,
        UnknownAfterIo,
    }

    impl From<Outcome> for InputResult {
        fn from(outcome: Outcome) -> Self {
            match outcome {
                Outcome::Completed => Self::Completed,
                Outcome::RejectedBeforeIo => Self::RejectedBeforeIo,
                Outcome::UnknownAfterIo => Self::UnknownAfterIo,
            }
        }
    }

    /// Receiver closure is not success or evidence of cancellation. Treat
    /// an unexpectedly dropped actor as unknown; never replay automatically.
    pub struct Receipt {
        id: Uuid,
        receiver: oneshot::Receiver<InputResult>,
    }

    impl Receipt {
        pub fn id(&self) -> Uuid { self.id }

        pub async fn result(self) -> InputResult {
            self.receiver.await.unwrap_or(InputResult::UnknownAfterIo)
        }
    }

    /// The actor owns the whole operation until it reports completion.
    /// A partial SSH write must retain this exact operation, not return it
    /// to the queue or allow the next operation to overtake it.
    pub struct Dispatch {
        id: Uuid,
        source: Source,
        operation: Operation,
    }

    impl Dispatch {
        pub fn id(&self) -> Uuid {
            self.id
        }

        pub fn source(&self) -> Source {
            self.source
        }

        pub fn operation(&self) -> &Operation {
            &self.operation
        }
    }

    /// Accepted user input invalidates Agent operations that are still
    /// queued. Report their IDs to the controller so cancellation cannot
    /// be confused with completion. Active I/O is never preempted here.
    pub struct Admission {
        pub id: Uuid,
        pub cancelled_agents: Vec<Uuid>,
    }

    pub struct Coordinator {
        state: State,
        users: VecDeque<Dispatch>,
        agents: VecDeque<Dispatch>,
        active: Option<Uuid>,
        receipts: HashMap<Uuid, oneshot::Sender<InputResult>>,
    }

    impl Default for Coordinator {
        fn default() -> Self {
            Self {
                state: State::Open,
                users: VecDeque::new(),
                agents: VecDeque::new(),
                active: None,
                receipts: HashMap::new(),
            }
        }
    }

    impl Coordinator {
        pub fn state(&self) -> State {
            self.state
        }

        /// Count the active operation as well as queued operations. With
        /// bounded writes this caps retained operation data at 256 KiB
        /// (excluding allocator overhead and any external caller buffers).
        pub fn outstanding(&self) -> usize {
            self.users.len() + self.agents.len() + usize::from(self.active.is_some())
        }

        pub fn submit_write(&mut self, source: Source, bytes: &[u8]) -> Result<Admission, Error> {
            if bytes.is_empty() || bytes.len() > MAX_INPUT_BYTES {
                return Err(Error::InvalidInput);
            }
            self.admit(source, Operation::Write(bytes.to_vec()))
        }

        /// Optional one-shot receipt for a future authorized adapter.
        /// This is scheduling only; it does not authorize or expose native IO.
        pub fn submit_tracked_write(&mut self, source: Source, bytes: &[u8])
            -> Result<(Admission, Receipt), Error> {
            let admission = self.submit_write(source, bytes)?;
            let (sender, receiver) = oneshot::channel();
            self.receipts.insert(admission.id, sender);
            let receipt = Receipt { id: admission.id, receiver };
            Ok((admission, receipt))
        }

        fn notify(&mut self, id: Uuid, result: InputResult) {
            if let Some(sender) = self.receipts.remove(&id) {
                let _ = sender.send(result);
            }
        }

        /// Resize belongs to the interactive user path and is ordered with
        /// user writes. It also invalidates not-yet-dispatched Agent writes.
        pub fn submit_resize(&mut self, cols: u16, rows: u16) -> Result<Admission, Error> {
            if !(20..=500).contains(&cols) || !(5..=200).contains(&rows) {
                return Err(Error::InvalidInput);
            }
            self.admit(Source::User, Operation::Resize { cols, rows })
        }

        fn admit(&mut self, source: Source, operation: Operation) -> Result<Admission, Error> {
            if self.state != State::Open {
                return Err(Error::Closed);
            }
            // User admission may reclaim queued Agent capacity but must
            // never discard existing user operations. Agent admission
            // reserves one slot for interactive input.
            let cancelled_agents: Vec<Uuid> = match source {
                Source::User => {
                    if self.users.len() + usize::from(self.active.is_some()) >= INPUT_QUEUE {
                        return Err(Error::Full);
                    }
                    self.agents.drain(..).map(|item| item.id).collect()
                }
                Source::Agent => {
                    if self.outstanding() >= INPUT_QUEUE - 1 {
                        return Err(Error::Full);
                    }
                    Vec::new()
                }
            };
            for id in &cancelled_agents {
                self.notify(*id, InputResult::CancelledBeforeDispatch);
            }
            let id = Uuid::new_v4();
            let item = Dispatch { id, source, operation };
            match source {
                Source::User => self.users.push_back(item),
                Source::Agent => self.agents.push_back(item),
            }
            Ok(Admission { id, cancelled_agents })
        }

        /// Cancellation succeeds only while the Agent operation is queued.
        /// Once dispatched, cancellation is a native lifecycle concern.
        pub fn cancel_agent(&mut self, id: Uuid) -> bool {
            let Some(index) = self.agents.iter().position(|item| item.id == id) else {
                return false;
            };
            self.agents.remove(index);
            self.notify(id, InputResult::CancelledBeforeDispatch);
            true
        }

        pub fn take_next(&mut self) -> Option<Dispatch> {
            if self.state != State::Open || self.active.is_some() {
                return None;
            }
            let item = self.users.pop_front().or_else(|| self.agents.pop_front())?;
            self.active = Some(item.id);
            Some(item)
        }

        /// Report completion exactly once. Unknown I/O seals the queue and
        /// returns all dropped IDs for explicit reconciliation. No replay.
        pub fn finish(&mut self, id: Uuid, outcome: Outcome) -> Result<Vec<Uuid>, Error> {
            if self.active != Some(id) {
                return Err(Error::NoMatchingDispatch);
            }
            self.active = None;
            self.notify(id, outcome.into());
            if outcome == Outcome::UnknownAfterIo {
                self.state = State::Failed;
                return Ok(self.drain());
            }
            if self.state == State::Closing {
                self.state = State::Closed;
            }
            Ok(Vec::new())
        }

        /// Stop admission and discard all queued operations. An active
        /// operation remains outstanding until its actor settles it.
        /// Closed here means scheduling is closed, not OS/SSH termination.
        pub fn close(&mut self) -> Vec<Uuid> {
            if self.state != State::Open {
                return Vec::new();
            }
            self.state = if self.active.is_some() {
                State::Closing
            } else {
                State::Closed
            };
            self.drain()
        }

        fn drain(&mut self) -> Vec<Uuid> {
            let ids: Vec<Uuid> = self.users.drain(..).chain(self.agents.drain(..)).map(|item| item.id).collect();
            for id in &ids { self.notify(*id, InputResult::CancelledBeforeDispatch); }
            ids
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[tokio::test]
        async fn tracked_receipts_report_cancellation_and_completion() {
            let mut queue = Coordinator::default();
            let (_, agent) = queue.submit_tracked_write(Source::Agent, b"agent").unwrap();
            let (user, receipt) = queue.submit_tracked_write(Source::User, b"user").unwrap();
            assert_eq!(user.cancelled_agents, vec![agent.id()]);
            assert_eq!(agent.result().await, InputResult::CancelledBeforeDispatch);
            let item = queue.take_next().unwrap();
            assert_eq!(item.id(), receipt.id());
            queue.finish(item.id(), Outcome::Completed).unwrap();
            assert_eq!(receipt.result().await, InputResult::Completed);
            assert!(queue.receipts.is_empty());
        }

        #[tokio::test]
        async fn tracked_receipts_distinguish_rejection_unknown_and_queue_drain() {
            let mut queue = Coordinator::default();
            let (_, rejected) = queue.submit_tracked_write(Source::Agent, b"reject").unwrap();
            let item = queue.take_next().unwrap();
            queue.finish(item.id(), Outcome::RejectedBeforeIo).unwrap();
            assert_eq!(rejected.result().await, InputResult::RejectedBeforeIo);
            let (_, active) = queue.submit_tracked_write(Source::Agent, b"active").unwrap();
            let item = queue.take_next().unwrap();
            let (_, queued) = queue.submit_tracked_write(Source::Agent, b"queued").unwrap();
            queue.finish(item.id(), Outcome::UnknownAfterIo).unwrap();
            assert_eq!(active.result().await, InputResult::UnknownAfterIo);
            assert_eq!(queued.result().await, InputResult::CancelledBeforeDispatch);
            assert!(queue.receipts.is_empty());
        }

        #[tokio::test]
        async fn tracked_close_and_actor_loss_are_not_success() {
            let mut queue = Coordinator::default();
            let (_, active) = queue.submit_tracked_write(Source::Agent, b"active").unwrap();
            queue.take_next().unwrap();
            let (_, queued) = queue.submit_tracked_write(Source::Agent, b"queued").unwrap();
            queue.close();
            assert_eq!(queued.result().await, InputResult::CancelledBeforeDispatch);
            drop(queue);
            assert_eq!(active.result().await, InputResult::UnknownAfterIo);
        }

        #[tokio::test]
        async fn tracked_explicit_cancel_is_single_use() {
            let mut queue = Coordinator::default();
            let (_, receipt) = queue.submit_tracked_write(Source::Agent, b"cancel").unwrap();
            assert!(queue.cancel_agent(receipt.id()));
            assert!(!queue.cancel_agent(receipt.id()));
            assert_eq!(receipt.result().await, InputResult::CancelledBeforeDispatch);
            assert!(queue.receipts.is_empty());
        }

        #[test]
        fn user_preempts_queued_agents_without_reordering_user_operations() {
            let mut queue = Coordinator::default();
            let first = queue.submit_write(Source::Agent, b"first").unwrap().id;
            let second = queue.submit_write(Source::Agent, b"second").unwrap().id;
            let user = queue.submit_write(Source::User, b"user").unwrap();
            assert_eq!(user.cancelled_agents, vec![first, second]);
            let resize = queue.submit_resize(100, 40).unwrap().id;
            let later_agent = queue.submit_write(Source::Agent, b"later").unwrap().id;
            for id in [user.id, resize, later_agent] {
                let next = queue.take_next().unwrap();
                assert_eq!(next.id(), id);
                assert!(queue.take_next().is_none());
                assert!(queue.finish(id, Outcome::Completed).unwrap().is_empty());
            }
            assert_eq!(queue.outstanding(), 0);
        }

        #[test]
        fn active_operation_is_not_interleaved_or_replayed() {
            let mut queue = Coordinator::default();
            let id = queue.submit_write(Source::Agent, b"abcdef").unwrap().id;
            let active = queue.take_next().unwrap();
            assert_eq!(active.operation(), &Operation::Write(b"abcdef".to_vec()));
            assert_eq!(active.source(), Source::Agent);
            let user = queue.submit_write(Source::User, b"user").unwrap();
            assert!(user.cancelled_agents.is_empty());
            assert!(!queue.cancel_agent(id));
            assert!(queue.take_next().is_none());
            assert_eq!(queue.finish(user.id, Outcome::Completed), Err(Error::NoMatchingDispatch));
            queue.finish(id, Outcome::Completed).unwrap();
            assert_eq!(queue.finish(id, Outcome::Completed), Err(Error::NoMatchingDispatch));
            assert_eq!(queue.take_next().unwrap().id(), user.id);
        }

        #[test]
        fn capacity_and_reserved_user_slot_are_bounded() {
            let mut queue = Coordinator::default();
            for _ in 0..INPUT_QUEUE - 1 {
                queue.submit_write(Source::Agent, &[0; MAX_INPUT_BYTES]).unwrap();
            }
            assert!(matches!(queue.submit_write(Source::Agent, b"x"), Err(Error::Full)));
            let active = queue.take_next().unwrap();
            assert_eq!(queue.outstanding(), INPUT_QUEUE - 1);
            assert!(matches!(queue.submit_write(Source::Agent, b"x"), Err(Error::Full)));
            assert_eq!(
                queue.submit_write(Source::User, b"user").unwrap().cancelled_agents.len(),
                INPUT_QUEUE - 2,
            );
            for _ in 0..INPUT_QUEUE - 2 {
                queue.submit_write(Source::User, b"x").unwrap();
            }
            assert_eq!(queue.outstanding(), INPUT_QUEUE);
            assert!(matches!(queue.submit_resize(80, 24), Err(Error::Full)));
            queue.finish(active.id(), Outcome::Completed).unwrap();
            assert_eq!(queue.outstanding(), INPUT_QUEUE - 1);
        }

        #[test]
        fn invalid_input_does_not_cancel_queued_work() {
            let mut queue = Coordinator::default();
            let id = queue.submit_write(Source::Agent, b"x").unwrap().id;
            assert!(matches!(queue.submit_write(Source::User, b""), Err(Error::InvalidInput)));
            assert!(matches!(
                queue.submit_write(Source::User, &[0; MAX_INPUT_BYTES + 1]),
                Err(Error::InvalidInput),
            ));
            assert!(matches!(queue.submit_resize(19, 24), Err(Error::InvalidInput)));
            assert!(queue.cancel_agent(id));
            assert!(!queue.cancel_agent(id));
            assert!(queue.take_next().is_none());
        }

        #[test]
        fn close_discards_queued_operations_and_waits_for_active_settlement() {
            let mut queue = Coordinator::default();
            let active = queue.submit_write(Source::User, b"active").unwrap().id;
            queue.take_next().unwrap();
            let user = queue.submit_resize(80, 24).unwrap().id;
            let agent = queue.submit_write(Source::Agent, b"agent").unwrap().id;
            assert_eq!(queue.close(), vec![user, agent]);
            assert_eq!(queue.state(), State::Closing);
            assert_eq!(queue.outstanding(), 1);
            assert!(queue.close().is_empty());
            assert!(queue.take_next().is_none());
            assert!(matches!(queue.submit_write(Source::User, b"x"), Err(Error::Closed)));
            queue.finish(active, Outcome::Completed).unwrap();
            assert_eq!(queue.state(), State::Closed);
            assert_eq!(queue.outstanding(), 0);
        }

        #[test]
        fn unknown_io_seals_queue_and_reports_dropped_ids() {
            let mut queue = Coordinator::default();
            let active = queue.submit_write(Source::Agent, b"partial").unwrap().id;
            queue.take_next().unwrap();
            let user = queue.submit_write(Source::User, b"user").unwrap().id;
            assert_eq!(queue.finish(active, Outcome::UnknownAfterIo).unwrap(), vec![user]);
            assert_eq!(queue.state(), State::Failed);
            assert!(queue.take_next().is_none());
            assert!(matches!(queue.submit_write(Source::Agent, b"retry"), Err(Error::Closed)));
            assert!(queue.close().is_empty());
            assert_eq!(queue.state(), State::Failed);
        }

        #[test]
        fn rejection_before_io_allows_next_operation_but_never_requeues() {
            let mut queue = Coordinator::default();
            let first = queue.submit_write(Source::Agent, b"first").unwrap().id;
            let second = queue.submit_write(Source::Agent, b"second").unwrap().id;
            assert_eq!(queue.take_next().unwrap().id(), first);
            queue.finish(first, Outcome::RejectedBeforeIo).unwrap();
            assert_eq!(queue.take_next().unwrap().id(), second);
            queue.finish(second, Outcome::Completed).unwrap();
            assert!(queue.close().is_empty());
            assert_eq!(queue.state(), State::Closed);
        }
    }
}

#[cfg(test)]
mod pty_environment_tests {
    use super::*;
    #[test]
    fn strips_service_and_provider_keys_case_insensitively_preserving_other_env() {
        let mut cmd=CommandBuilder::new_default_prog();
        let protected=["WINKTERM_WEB_ACCESS_KEY","WINKTERM_RBAC_USERS_JSON","winkterm_new_key",
            "OPENAI_API_KEY","Anthropic_Api_Key","GEMINI_API_KEY"];
        for key in protected { cmd.env(key,"synthetic"); }
        cmd.env("APP_VISIBLE_TEST_FIXTURE","preserve");
        strip_service_pty_env(&mut cmd);
        for key in protected { assert!(cmd.get_env(key).is_none()); }
        assert_eq!(cmd.get_env("APP_VISIBLE_TEST_FIXTURE"), Some(std::ffi::OsStr::new("preserve")));
    }
}

#[cfg(test)]
mod desktop_shutdown_tests {
    use super::*;
    #[test]
    fn shutdown_permanently_rejects_new_local_and_cross_registry_reservations() {
        let local=Sessions::default();
        let remote=crate::ssh_terminal::RemoteSessions::default();
        local.shutdown().unwrap();
        assert!(local.get_or_create("closed").is_err());
        assert!(local.reserve_remote(&remote,"closed","conn","owner").is_err());
        assert_eq!(local.active_workers(),0);
    }
}
