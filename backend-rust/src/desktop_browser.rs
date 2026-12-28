//! Private anonymous-pipe broker. No URL or cookie passes through the webview.
//! The launcher independently checks URLs before handing them to the OS.
use std::{
    io::{self, BufRead, Read, Write},
    sync::Mutex,
    time::Duration,
};
use tokio::sync::oneshot;
use uuid::Uuid;

const MAX_ACK: usize = 256;
static PENDING: Mutex<Option<(Uuid, oneshot::Sender<bool>)>> = Mutex::new(None);

/// Called only by the desktop parent's stdin watcher. EOF still controls shutdown.
/// Ignore invalid acknowledgements; they cannot invoke any operation.
pub fn read_parent(mut input: impl BufRead) -> io::Result<()> {
    loop {
        let mut line = Vec::new();
        let n = (&mut input).take((MAX_ACK + 1) as u64).read_until(b'\n', &mut line)?;
        if n == 0 { return Ok(()); }
        if line.len() > MAX_ACK || line.last() != Some(&b'\n') {
            // Malformed parent protocol: fail closed.
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid desktop parent frame"));
        }
        acknowledge(&line);
    }
}

fn acknowledge(line: &[u8]) {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) else { return; };
    if v.as_object().is_none_or(|o| o.len() != 3) || v["event"] != "browser-result" {
        return;
    }
    let (Some(id), Some(opened)) = (v["id"].as_str().and_then(|s| Uuid::parse_str(s).ok()), v["opened"].as_bool()) else { return; };
    if let Ok(mut pending) = PENDING.lock() {
        if pending.as_ref().is_some_and(|(key, _)| *key == id) {
            if let Some((_, tx)) = pending.take() { let _ = tx.send(opened); }
        }
    }
}

pub(crate) async fn open(url: String) -> bool {
    if !crate::desktop_browser_url::valid_browser_url(&url) ||
        std::env::var("WINKTERM_DESKTOP_READY").as_deref() != Ok("1") {
        return false;
    }
    let id = Uuid::new_v4();
    let (tx, rx) = oneshot::channel();
    {
        let Ok(mut p) = PENDING.lock() else { return false; };
        if p.is_some() { return false; }
        *p = Some((id, tx));
    }
    struct Cleanup(Uuid);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            if let Ok(mut p) = PENDING.lock() {
                if p.as_ref().is_some_and(|(id, _)| *id == self.0) { p.take(); }
            }
        }
    }
    let _cleanup = Cleanup(id);
    // stdout in desktop mode is a private control pipe, not a log.
    let frame = serde_json::json!({"event":"browser-open","id":id.to_string(),"url":url});
    let written = {
        let mut out = io::stdout().lock();
        writeln!(out, "{frame}").and_then(|_| out.flush())
    };
    if written.is_err() { return false; }
    matches!(tokio::time::timeout(Duration::from_secs(8), rx).await, Ok(Ok(true)))
}
