//! Dedicated bounded VNC byte-stream actor for the experimental socket route.
//! A worker owns the transport and admission permit until actual teardown.
use crate::{auth::ApiLease, storage::Store, vnc_tunnel::VncTunnel, vault::CredentialInfo, work_limit::WorkPermit};
use std::{
    io::{self, Read, Write},
    sync::{Arc, atomic::{AtomicBool, Ordering}},
    time::{Duration, Instant},
};
use tokio::{sync::{mpsc, oneshot}, task::JoinHandle};

pub(crate) const CHUNK: usize = 16 * 1024;
const QUEUE: usize = 16;
const POLL: Duration = Duration::from_millis(5);
const RECHECK: Duration = Duration::from_millis(500);
const STALL: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum InputError { InvalidSize, Full, Closed }

pub(crate) struct VncActor {
    input: mpsc::Sender<Vec<u8>>,
    output: mpsc::Receiver<Vec<u8>>,
    ready: Option<oneshot::Receiver<bool>>,
    worker: Option<JoinHandle<()>>,
    active: Arc<AtomicBool>,
}

impl VncActor {
    // The caller must obtain a worker permit and an authenticated ticket
    // claim before starting. The worker retains the permit through cleanup.
    pub(crate) fn start(permit: WorkPermit, store: Arc<Store>, lease: ApiLease,
        expected: CredentialInfo, port: u16) -> Self {
        let (input, rx) = mpsc::channel(QUEUE);
        let (tx, output) = mpsc::channel(QUEUE);
        let (ready_tx, ready) = oneshot::channel();
        let active = Arc::new(AtomicBool::new(true));
        let running = active.clone();
        let worker = permit.spawn(move || {
            let _stop = StopOnDrop(running.clone());
            let allowed = || running.load(Ordering::Acquire) && !tx.is_closed();
            let mut tunnel = match VncTunnel::connect_bound_checked(&store, &lease, &expected.id, port, Some(&expected), &allowed) {
                Ok(tunnel) => tunnel,
                Err(_) => { let _ = ready_tx.send(false); return; }
            };
            if !allowed() || tunnel.revalidate(&store, &lease).is_err() { return; }
            tunnel.ssh.set_nonblocking();
            if ready_tx.send(true).is_err() { return; }
            // Do not share the libssh2 channel or session across threads.
            pump(&mut tunnel, rx, tx, &running, &store, &lease);
            // Drop the whole transport before the worker releases capacity.
            drop(tunnel);
        });
        Self { input, output, ready: Some(ready), worker: Some(worker), active }
    }

    /// Cancellation-safe even if the caller times out while setup is running:
    /// dropping the actor signals cancellation; worker keeps its own permit.
    pub(crate) async fn ready(&mut self) -> bool {
        match self.ready.take() {
            Some(ready) => ready.await.unwrap_or(false),
            None => false,
        }
    }

    pub(crate) fn send(&self, bytes: &[u8]) -> Result<(), InputError> {
        if bytes.is_empty() || bytes.len() > CHUNK { return Err(InputError::InvalidSize); }
        if !self.active.load(Ordering::Acquire) { return Err(InputError::Closed); }
        match self.input.try_send(bytes.to_vec()) {
            Ok(()) => Ok(()),
            Err(mpsc::error::TrySendError::Full(_)) => {
                // RFB is a byte stream. A rejected frame must close the
                // connection, not silently skip bytes and keep forwarding.
                self.stop();
                Err(InputError::Full)
            }
            Err(mpsc::error::TrySendError::Closed(_)) => Err(InputError::Closed),
        }
    }

    pub(crate) async fn recv(&mut self) -> Option<Vec<u8>> {
        self.output.recv().await
    }

    pub(crate) fn stop(&self) { self.active.store(false, Ordering::Release); }

    pub(crate) async fn finish(mut self) -> Result<(), tokio::task::JoinError> {
        self.stop();
        self.output.close();
        match self.worker.take() {
            Some(worker) => worker.await,
            None => Ok(()),
        }
    }
}

impl Drop for VncActor {
    fn drop(&mut self) { self.stop(); }
}

struct StopOnDrop(Arc<AtomicBool>);
impl Drop for StopOnDrop {
    fn drop(&mut self) { self.0.store(false, Ordering::Release); }
}

struct Pending {
    bytes: Vec<u8>,
    offset: usize,
    last_progress: Instant,
}
impl Pending {
    fn new(bytes: Vec<u8>, now: Instant) -> Self {
        Self { bytes, offset: 0, last_progress: now }
    }
    /// Retain the exact remaining slice across WouldBlock/Interrupted.
    fn write_step(&mut self, out: &mut impl Write, now: Instant) -> io::Result<bool> {
        if now.duration_since(self.last_progress) >= STALL {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match out.write(&self.bytes[self.offset..]) {
            Ok(0) => Err(io::ErrorKind::WriteZero.into()),
            Ok(n) if n <= self.bytes.len() - self.offset => {
                self.offset += n;
                self.last_progress = now;
                Ok(self.offset == self.bytes.len())
            }
            Ok(_) => Err(io::ErrorKind::InvalidData.into()),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(false),
            Err(e) => Err(e),
        }
    }
}

fn pump(tunnel: &mut VncTunnel, mut input: mpsc::Receiver<Vec<u8>>,
    output: mpsc::Sender<Vec<u8>>, active: &AtomicBool, store: &Store, lease: &ApiLease) {
    let mut pending: Option<Pending> = None;
    let mut blocked_since = None;
    let mut next_check = Instant::now();
    let mut scratch = [0u8; CHUNK];
    while active.load(Ordering::Acquire) && !output.is_closed() {
        let now = Instant::now();
        if now >= next_check {
            if tunnel.revalidate(store, lease).is_err() { break; }
            next_check = Instant::now() + RECHECK;
        }
        if !active.load(Ordering::Acquire) { break; }
        if pending.is_none() {
            match input.try_recv() {
                Ok(bytes) => pending = Some(Pending::new(bytes, Instant::now())),
                Err(mpsc::error::TryRecvError::Empty) => {}
                Err(mpsc::error::TryRecvError::Disconnected) => break,
            }
        }
        if let Some(item) = &mut pending {
            match item.write_step(&mut tunnel.channel, Instant::now()) {
                Ok(true) => pending = None,
                Ok(false) => {}
                Err(_) => break,
            }
        }
        if !active.load(Ordering::Acquire) { break; }
        // Reserve queue space BEFORE reading bytes from libssh2. Backpressure
        // never discards an individual RFB frame and continues the stream.
        match output.try_reserve() {
            Ok(slot) => {
                blocked_since = None;
                match tunnel.channel.read(&mut scratch) {
                    Ok(n) if n > 0 => slot.send(scratch[..n].to_vec()),
                    Ok(_) => {}
                    Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                    Err(_) => break,
                }
                if tunnel.channel.eof() { break; }
            }
            Err(mpsc::error::TrySendError::Full(_)) => {
                let since = blocked_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= STALL { break; }
            }
            Err(mpsc::error::TrySendError::Closed(_)) => break,
        }
        std::thread::sleep(POLL);
    }
    // No textual status marker in the binary stream. Closing the sender
    // signals EOF. Future WebSocket consumer must independently validate
    // authorization before forwarding any buffered bytes to the browser.
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct Writer { steps: VecDeque<io::Result<usize>>, seen: Vec<Vec<u8>> }
    impl Write for Writer {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.seen.push(data.to_vec());
            self.steps.pop_front().unwrap()
        }
        fn flush(&mut self) -> io::Result<()> { Ok(()) }
    }

    #[test]
    fn partial_write_and_retry_preserve_exact_bytes() {
        let start = Instant::now();
        let mut pending = Pending::new(vec![0, 255, 3, 4], start);
        let mut writer = Writer {
            steps: VecDeque::from([Ok(2), Err(io::ErrorKind::WouldBlock.into()),
                Err(io::ErrorKind::Interrupted.into()), Ok(2)]),
            seen: vec![],
        };
        for _ in 0..3 { assert!(!pending.write_step(&mut writer, start).unwrap()); }
        assert!(pending.write_step(&mut writer, start).unwrap());
        assert_eq!(writer.seen, vec![vec![0,255,3,4], vec![3,4], vec![3,4], vec![3,4]]);
    }

    #[test]
    fn write_stall_is_bounded_and_never_retries_zero_write() {
        let now = Instant::now();
        let mut pending = Pending::new(vec![1], now);
        let mut writer = Writer { steps: VecDeque::from([Ok(0)]), seen: vec![] };
        assert_eq!(pending.write_step(&mut writer, now + STALL).unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(writer.seen.is_empty());
        assert_eq!(pending.write_step(&mut writer, now).unwrap_err().kind(), io::ErrorKind::WriteZero);
    }

    #[tokio::test]
    async fn input_queue_is_bounded_and_overload_closes_actor() {
        let (input, _rx) = mpsc::channel(QUEUE);
        let (_tx, output) = mpsc::channel(QUEUE);
        let actor = VncActor { input, output, ready: None, worker: None,
            active: Arc::new(AtomicBool::new(true)) };
        assert_eq!(actor.send(&[]), Err(InputError::InvalidSize));
        assert_eq!(actor.send(&vec![0; CHUNK + 1]), Err(InputError::InvalidSize));
        for _ in 0..QUEUE { assert_eq!(actor.send(&vec![0; CHUNK]), Ok(())); }
        assert_eq!(actor.send(&[1]), Err(InputError::Full));
        assert_eq!(actor.send(&[2]), Err(InputError::Closed));
    }
}
