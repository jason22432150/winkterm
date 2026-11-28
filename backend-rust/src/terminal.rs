//! Bounded, reconnectable local PTY sessions.
//! SSH, agent command interception and persistent PTYs are intentionally
//! disabled until their authorization and lifecycle tests are in place.

use anyhow::{anyhow, bail, Result};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::{
    collections::{HashMap, VecDeque},
    io::{Read, Write},
    sync::{Arc, Mutex},
};
use tokio::sync::broadcast;

const MAX_REPLAY_BYTES: usize = 256 * 1024;

pub struct Terminal {
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    child: Mutex<Box<dyn Child + Send + Sync>>,
    pub output: broadcast::Sender<Vec<u8>>,
    replay: Arc<Mutex<VecDeque<u8>>>,
}

impl Terminal {
    fn spawn() -> Result<Arc<Self>> {
        let system = native_pty_system();
        let pair = system.openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        let mut command = CommandBuilder::new_default_prog();
        command.env("TERM", "xterm-256color");
        let child = pair.slave.spawn_command(command)?;
        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        drop(pair.slave);

        let (output, _) = broadcast::channel::<Vec<u8>>(128);
        let replay = Arc::new(Mutex::new(VecDeque::new()));
        let session = Arc::new(Self {
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            child: Mutex::new(child),
            output: output.clone(),
            replay: replay.clone(),
        });

        std::thread::Builder::new()
            .name("winkterm-pty-read".to_owned())
            .spawn(move || {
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
        let mut writer = self.writer.lock().map_err(|_| anyhow!("PTY writer poisoned"))?;
        writer.write_all(data)?;
        writer.flush()?;
        Ok(())
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        if !(20..=500).contains(&cols) || !(5..=200).contains(&rows) {
            bail!("Terminal dimensions outside safe bounds");
        }
        self.master.lock().map_err(|_| anyhow!("PTY master poisoned"))?.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        Ok(())
    }

    pub fn replay(&self) -> Vec<u8> {
        self.replay
            .lock()
            .map(|history| history.iter().copied().collect())
            .unwrap_or_default()
    }

    fn stop(&self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
        }
    }
}

#[derive(Default)]
pub struct Sessions {
    sessions: Mutex<HashMap<String, Arc<Terminal>>>,
}

impl Sessions {
    pub fn contains_id(&self, id: &str) -> bool {
        self.sessions.lock().is_ok_and(|sessions| sessions.contains_key(id))
    }

    pub fn get_or_create(&self, id: &str) -> Result<Arc<Terminal>> {
        if !valid_session_id(id) {
            bail!("Invalid terminal session id");
        }
        let mut sessions = self.sessions.lock().map_err(|_| anyhow!("Sessions poisoned"))?;
        if let Some(session) = sessions.get(id) {
            return Ok(session.clone());
        }
        // Limit PTY count in the alpha service; no unbounded process spawning.
        if sessions.len() >= 16 {
            bail!("Maximum number of terminal sessions reached");
        }
        let session = Terminal::spawn()?;
        sessions.insert(id.to_owned(), session.clone());
        Ok(session)
    }

    pub fn list_ids(&self) -> Result<Vec<String>> {
        let sessions = self.sessions.lock().map_err(|_| anyhow!("Sessions poisoned"))?;
        Ok(sessions.keys().cloned().collect())
    }

    pub fn close(&self, id: &str) -> Result<bool> {
        let session = self.sessions.lock().map_err(|_| anyhow!("Sessions poisoned"))?.remove(id);
        if let Some(session) = session {
            session.stop();
            Ok(true)
        } else {
            Ok(false)
        }
    }
}

impl Drop for Sessions {
    fn drop(&mut self) {
        if let Ok(sessions) = self.sessions.lock() {
            for session in sessions.values() {
                session.stop();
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
}
