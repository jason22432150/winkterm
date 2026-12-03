//! Local-only Codex CLI diagnostics and bounded JSONL protocol foundation.
//! No HTTP route, agent invocation, auth file parsing or provider registration.
//! A read-only Codex sandbox is not equivalent to a text-only model.
use std::{ffi::OsString, path::Path, process::Stdio, time::Duration};
use tokio::io::{AsyncRead, AsyncReadExt};
use serde::Serialize;
use serde_json::Value;

const MAX_PROBE_OUTPUT: usize = 8192;
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_LINE: usize = 64 * 1024;
const MAX_STREAM: usize = 1024 * 1024;
const MAX_ANSWER: usize = 8192;
const MAX_EVENTS: usize = 4096;

#[derive(Debug, Serialize)]
struct Diagnostic {
    cli_version: String,
    credentials_present: bool,
    inference_verified: bool,
}

async fn capture(mut pipe: impl AsyncRead + Unpin) -> anyhow::Result<Vec<u8>> {
    let mut output = Vec::new();
    let mut buffer = [0u8; 1024];
    loop {
        let n = pipe.read(&mut buffer).await.map_err(|_| anyhow::anyhow!("Codex diagnostic pipe failed"))?;
        if n == 0 { return Ok(output); }
        anyhow::ensure!(n <= MAX_PROBE_OUTPUT.saturating_sub(output.len()), "Codex diagnostic output limit exceeded");
        output.extend_from_slice(&buffer[..n]);
    }
}

async fn probe(binary: &Path, args: &[&str]) -> anyhow::Result<(bool, Vec<u8>)> {
    let mut child = tokio::process::Command::new(binary).args(args)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .kill_on_drop(true).spawn().map_err(|_| anyhow::anyhow!("Cannot start Codex diagnostic"))?;
    let stdout = child.stdout.take().ok_or_else(|| anyhow::anyhow!("Codex diagnostic pipe unavailable"))?;
    let stderr = child.stderr.take().ok_or_else(|| anyhow::anyhow!("Codex diagnostic pipe unavailable"))?;
    let result = tokio::time::timeout(PROBE_TIMEOUT, async {
        let (status, out, _err) = tokio::try_join!(
            async { child.wait().await.map_err(|_| anyhow::anyhow!("Codex diagnostic wait failed")) },
            capture(stdout), capture(stderr)
        )?;
        Ok::<_, anyhow::Error>((status.success(), out))
    }).await;
    match result {
        Ok(Ok(value)) => Ok(value),
        other => {
            // Direct-child cleanup only. This diagnostic trusts the local
            // operator-selected executable; it is never a remote subprocess API.
            let _ = child.start_kill();
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            match other {
                Ok(Err(error)) => Err(error),
                Err(_) => anyhow::bail!("Codex diagnostic timed out"),
                Ok(Ok(_)) => unreachable!(),
            }
        }
    }
}

fn version(output: &[u8]) -> anyhow::Result<String> {
    let text = std::str::from_utf8(output).map_err(|_| anyhow::anyhow!("Unrecognized Codex CLI version"))?;
    let v = text.trim().strip_prefix("codex-cli ").ok_or_else(|| anyhow::anyhow!("Unrecognized Codex CLI version"))?;
    let core = v.split(['-', '+']).next().unwrap_or("");
    let parts: Vec<_> = core.split('.').collect();
    anyhow::ensure!(v.len() <= 64 && v.bytes().all(|c| c.is_ascii_alphanumeric() || b".-+".contains(&c)) &&
        parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit())),
        "Unrecognized Codex CLI version");
    Ok(v.to_owned())
}

pub(crate) fn executable(path: &Path) -> anyhow::Result<std::path::PathBuf> {
    anyhow::ensure!(path.is_absolute(), "Codex executable must be an absolute path");
    let path = path.canonicalize().map_err(|_| anyhow::anyhow!("Codex executable unavailable"))?;
    anyhow::ensure!(path.is_file(), "Codex executable unavailable");
    #[cfg(windows)]
    anyhow::ensure!(path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("exe")),
        "Select the native Codex executable, not a shell wrapper");
    Ok(path)
}

/// Explicit local operator command. No listener/database access, login,
/// logout, token extraction or inference. Raw child output is never printed.
pub async fn run_check(args: &[OsString]) -> anyhow::Result<()> {
    anyhow::ensure!(args.len() == 2 && args[0] == "--binary",
        "Usage: winkterm-rust codex-check --binary <absolute native Codex executable>");
    let binary = executable(Path::new(&args[1]))?;
    let (ok, output) = probe(&binary, &["--version"]).await?;
    anyhow::ensure!(ok, "Codex version check failed");
    let cli_version = version(&output)?;
    let (credentials_present, _) = probe(&binary, &["login", "status"]).await?;
    println!("{}", serde_json::to_string(&Diagnostic { cli_version, credentials_present, inference_verified: false })?);
    Ok(())
}

/// A future adapter must constrain execution before dispatch. Rejecting
/// tool events here cannot undo any work the agent already performed.
/// This parser only accepts the documented single-turn text subset.
#[derive(Default)]
pub struct TextTurn {
    stage: u8,
    bytes: usize,
    events: usize,
    answer: Option<String>,
    failed: bool,
}

impl TextTurn {
    pub fn line(&mut self, line: &[u8]) -> Result<(), &'static str> {
        if self.failed { return Err("Codex turn rejected"); }
        let result = self.accept(line);
        if result.is_err() {
            self.failed = true;
            self.answer = None;
        }
        result
    }
    fn accept(&mut self, line: &[u8]) -> Result<(), &'static str> {
        if line.len() > MAX_LINE || line.len() > MAX_STREAM.saturating_sub(self.bytes) ||
            self.events >= MAX_EVENTS || self.stage == 3 {
            return Err("Codex event limit or sequence violation");
        }
        self.bytes += line.len();
        self.events += 1;
        let event: Value = serde_json::from_slice(line).map_err(|_| "Invalid Codex JSONL")?;
        match (self.stage, event.get("type").and_then(Value::as_str)) {
            (0, Some("thread.started")) if event.get("thread_id").and_then(Value::as_str)
                .is_some_and(|id| !id.is_empty() && id.len() <= 128) => { self.stage = 1; }
            (1, Some("turn.started")) => { self.stage = 2; }
            (2, Some("item.completed")) => {
                let item = event.get("item").ok_or("Invalid Codex item")?;
                match item.get("type").and_then(Value::as_str) {
                    Some("agent_message") => {
                        let text = item.get("text").and_then(Value::as_str).ok_or("Invalid Codex message")?;
                        if self.answer.is_some() || text.trim().is_empty() || text.len() > MAX_ANSWER {
                            return Err("Invalid or multiple Codex answers");
                        }
                        self.answer = Some(text.to_owned());
                    }
                    Some("reasoning") => {}, // Never retain or return reasoning.
                    _ => return Err("Codex item outside text-only subset"),
                }
            }
            (2, Some("item.started" | "item.updated")) => {
                let kind = event.get("item").and_then(|i| i.get("type")).and_then(Value::as_str);
                if !matches!(kind, Some("agent_message" | "reasoning")) {
                    return Err("Codex item outside text-only subset");
                }
            }
            (2, Some("turn.completed")) if self.answer.is_some() => { self.stage = 3; }
            _ => return Err("Unexpected Codex event"),
        }
        Ok(())
    }
    /// Require both protocol completion and successful process termination.
    pub fn finish(self, process_success: bool) -> Result<String, &'static str> {
        if self.failed || self.stage != 3 || !process_success { return Err("Incomplete Codex turn"); }
        self.answer.ok_or("Missing Codex answer")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const START: &[u8] = br#"{"type":"thread.started","thread_id":"fixture"}"#;
    const TURN: &[u8] = br#"{"type":"turn.started"}"#;
    const ANSWER: &[u8] = br#"{"type":"item.completed","item":{"id":"item_1","type":"agent_message","text":"Answer"}}"#;
    const DONE: &[u8] = br#"{"type":"turn.completed","usage":{"input_tokens":1,"output_tokens":2}}"#;

    #[test]
    fn version_is_bounded_and_does_not_echo_raw_output() {
        assert_eq!(version(b"codex-cli 0.123.4\n").unwrap(), "0.123.4");
        assert_eq!(version(b"codex-cli 0.123.4-alpha.1\n").unwrap(), "0.123.4-alpha.1");
        for bad in [b"secret".as_slice(), b"codex-cli 0.1.2\nsecret", b"codex-cli 0.1", b"codex-cli 0.1.2;"] {
            assert!(version(bad).is_err());
        }
        assert!(executable(Path::new("codex")).is_err());
    }

    #[test]
    fn successful_text_turn_discards_reasoning() {
        let mut parser = TextTurn::default();
        for line in [START,TURN,br#"{"type":"item.completed","item":{"type":"reasoning","text":"private"}}"#.as_slice(),ANSWER,DONE] {
            parser.line(line).unwrap();
        }
        assert_eq!(parser.finish(true).unwrap(),"Answer");
    }
    #[test]
    fn rejects_tools_errors_and_unfinished_turns() {
        for bad in [
            br#"{"type":"item.started","item":{"type":"command_execution"}}"#.as_slice(),
            br#"{"type":"item.completed","item":{"type":"file_change"}}"#,
            br#"{"type":"item.updated","item":{"type":"mcp_tool_call"}}"#,
            br#"{"type":"turn.failed"}"#, br#"{"type":"error"}"#, b"not json",
        ] {
            let mut parser = TextTurn::default();
            parser.line(START).unwrap(); parser.line(TURN).unwrap();
            assert!(parser.line(bad).is_err());
            assert!(parser.line(ANSWER).is_err());
            assert!(parser.finish(true).is_err());
        }
        for success in [true,false] {
            let mut parser = TextTurn::default();
            parser.line(START).unwrap(); parser.line(TURN).unwrap(); parser.line(ANSWER).unwrap();
            if !success { parser.line(DONE).unwrap(); }
            assert!(parser.finish(success).is_err());
        }
    }
    #[test]
    fn rejects_duplicate_answer_trailing_event_and_large_line() {
        for bad in [ANSWER, &vec![b'x';MAX_LINE+1]] {
            let mut parser = TextTurn::default();
            parser.line(START).unwrap(); parser.line(TURN).unwrap(); parser.line(ANSWER).unwrap();
            assert!(parser.line(bad).is_err());
            assert!(parser.finish(true).is_err());
        }
        let mut parser = TextTurn::default();
        for line in [START,TURN,ANSWER,DONE] { parser.line(line).unwrap(); }
        assert!(parser.line(DONE).is_err());
        assert!(parser.finish(true).is_err());
    }
    #[tokio::test]
    async fn diagnostic_capture_limit() {
        assert_eq!(capture(&b"fixture"[..]).await.unwrap(),b"fixture");
        assert!(capture(&vec![0u8;MAX_PROBE_OUTPUT+1][..]).await.is_err());
    }
}
