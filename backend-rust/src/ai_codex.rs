//! Local-only Codex CLI diagnostics and bounded JSONL protocol foundation.
//! No HTTP route, agent invocation, auth file parsing or provider registration.
//! A read-only Codex sandbox is not equivalent to a text-only model.
use std::{ffi::OsString, path::Path, time::Duration};
#[cfg(unix)]
use std::process::Stdio;
#[cfg(any(unix, windows))]
use zeroize::Zeroizing;
use serde_json::Value;

const MAX_PROBE_OUTPUT: usize = 8192;
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

// A cold x86_64 Codex binary can need extra startup time under Rosetta.
// Select a bounded version-only deadline from the OS, not caller input.
// Native diagnostics and login-status probes retain the original deadline.
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
fn version_probe_timeout() -> Duration {
    let mut translated: libc::c_int = 0;
    let mut size = std::mem::size_of::<libc::c_int>();
    // SAFETY: the name is NUL-terminated; the writable value and length are
    // valid for the call. No new value is supplied (read-only sysctl).
    let result = unsafe {
        libc::sysctlbyname(
            c"sysctl.proc_translated".as_ptr(),
            (&mut translated as *mut libc::c_int).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if result == 0 && size == std::mem::size_of::<libc::c_int>() && translated == 1 {
        Duration::from_secs(30)
    } else {
        PROBE_TIMEOUT
    }
}

#[cfg(not(all(target_os = "macos", target_arch = "x86_64")))]
fn version_probe_timeout() -> Duration {
    PROBE_TIMEOUT
}
const MAX_LINE: usize = 64 * 1024;
const MAX_STREAM: usize = 1024 * 1024;
const MAX_ANSWER: usize = 8192;
const MAX_EVENTS: usize = 4096;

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

/// Offline version-only diagnostic. An explicitly selected, previously
/// nonexistent root is created privately; it is never reused or recursively
/// removed. The operator must trust the executable and parent directory.
/// HOME isolation is not OS-level filesystem or keychain isolation.
#[cfg(unix)]
fn prepare_offline_root(root: &Path) -> anyhow::Result<std::path::PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    anyhow::ensure!(root.is_absolute() && root.file_name().is_some(),
        "Offline Codex root must be an absolute new directory");
    let parent = root.parent().ok_or_else(|| anyhow::anyhow!("Offline Codex parent unavailable"))?
        .canonicalize().map_err(|_| anyhow::anyhow!("Offline Codex parent unavailable"))?;
    let root = parent.join(root.file_name().unwrap());
    let mut builder = std::fs::DirBuilder::new();
    builder.mode(0o700);
    builder.create(&root).map_err(|_| anyhow::anyhow!("Cannot create new offline Codex root"))?;
    let metadata = std::fs::symlink_metadata(&root)
        .map_err(|_| anyhow::anyhow!("Offline Codex root unavailable"))?;
    // SAFETY: geteuid has no preconditions.
    anyhow::ensure!(metadata.is_dir() && metadata.uid() == unsafe { libc::geteuid() } &&
        metadata.mode() & 0o777 == 0o700, "Offline Codex root is not private");
    for name in ["home", "codex", "work", "tmp"] {
        builder.create(root.join(name))
            .map_err(|_| anyhow::anyhow!("Cannot prepare offline Codex directory"))?;
    }
    Ok(root)
}

#[cfg(unix)]
fn verify_login_root(root: &Path) -> anyhow::Result<std::path::PathBuf> {
    use std::os::unix::fs::MetadataExt;
    anyhow::ensure!(root.is_absolute() && root.file_name().is_some(), "Invalid Codex login root");
    let parent = root.parent().ok_or_else(|| anyhow::anyhow!("Invalid Codex login root"))?
        .canonicalize().map_err(|_| anyhow::anyhow!("Invalid Codex login root"))?;
    let root = parent.join(root.file_name().unwrap());
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    for path in [root.clone(), root.join("home"), root.join("codex"), root.join("work"), root.join("tmp")] {
        let meta = std::fs::symlink_metadata(path).map_err(|_| anyhow::anyhow!("Invalid Codex login directory"))?;
        anyhow::ensure!(meta.is_dir() && meta.uid() == uid && meta.mode() & 0o777 == 0o700,
            "Codex login directory is not private");
    }
    Ok(root)
}

#[cfg(any(unix, windows))]
#[derive(Clone, Copy)]
enum Probe { Version, LoginStatus }

#[cfg(any(unix, windows))]
fn checked_output(output: crate::ai_local_exec::LocalOutput, probe: Probe) -> anyhow::Result<serde_json::Value> {
    // The CLI may include sensitive details in either stream. Do not print
    // or interpret login-status text; zeroize captured buffers on return.
    let stdout = Zeroizing::new(output.stdout);
    let stderr = Zeroizing::new(output.stderr);
    anyhow::ensure!(stdout.len() <= MAX_PROBE_OUTPUT && stderr.len() <= MAX_PROBE_OUTPUT,
        "Codex diagnostic output limit exceeded");
    match probe {
        Probe::Version => {
            anyhow::ensure!(output.exit_code == Some(0),
                "Offline Codex version check failed (exit code: {:?})", output.exit_code);
            Ok(serde_json::Value::String(version(&stdout)?))
        }
        Probe::LoginStatus => match output.exit_code {
            Some(0) => Ok(serde_json::Value::Bool(true)),
            Some(_) => Ok(serde_json::Value::Null),
            None => anyhow::bail!("Codex login status did not complete normally"),
        }
    }
}

#[cfg(unix)]
fn unix_probe_failure(error: &'static str) -> anyhow::Error {
    // Only fixed supervisor classifications may cross the diagnostic boundary.
    let category = match error {
        "Local command timed out" => "Offline Codex probe timed out",
        "Local process group cleanup could not be verified" |
        "Local process group cleanup failed" |
        "Local command cleanup failed" => "Offline Codex process cleanup failed",
        "Local command wait failed" => "Offline Codex process wait failed",
        "Local command output limit exceeded" => "Offline Codex probe output limit exceeded",
        "Local command output unavailable" => "Offline Codex probe output unavailable",
        "Local command cancelled" => "Offline Codex probe cancelled",
        _ => "Offline Codex probe or cleanup failed",
    };
    anyhow::anyhow!(category)
}

#[cfg(unix)]
async fn isolated_probe(binary: &Path, root: &Path, deadline: Duration, probe: Probe) -> anyhow::Result<serde_json::Value> {
    use crate::ai_local_exec::{spawn_group, supervise_group};
    let mut cmd = tokio::process::Command::new(binary);
    match probe {
        Probe::Version => { cmd.arg("--version"); }
        Probe::LoginStatus => { cmd.args(["login", "status"]); }
    }
    cmd.current_dir(root.join("work"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HOME", root.join("home"))
        .env("CODEX_HOME", root.join("codex"))
        .env("TMPDIR", root.join("tmp"))
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = spawn_group(cmd).map_err(|error| {
        // Preserve only a numeric OS error for diagnostics, never command paths or output.
        anyhow::anyhow!("Cannot start offline Codex diagnostic (OS error: {:?})", error.raw_os_error())
    })?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    // Await cleanup before returning. The supervisor's pipe limit is 32 KiB;
    // the diagnostic additionally rejects either stream above 8 KiB.
    let worker = tokio::spawn(supervise_group(child, deadline, tx, None));
    let result = rx.await.map_err(|_| anyhow::anyhow!("Offline Codex supervisor unavailable"))?;
    worker.await.map_err(|_| anyhow::anyhow!("Offline Codex supervisor failed"))?;
    let output = result.map_err(unix_probe_failure)?;
    checked_output(output, probe)
}

#[cfg(windows)]
fn prepare_offline_root(root: &Path) -> anyhow::Result<std::path::PathBuf> {
    crate::ai_windows_exec::prepare_codex_root(root)
        .map_err(|_| anyhow::anyhow!("Cannot create or verify private offline Codex directory"))
}

#[cfg(windows)]
fn verify_login_root(root: &Path) -> anyhow::Result<std::path::PathBuf> {
    crate::ai_windows_exec::verify_codex_root(root)
        .map_err(|_| anyhow::anyhow!("Cannot verify private Codex login directory"))
}

#[cfg(windows)]
async fn isolated_probe(binary: &Path, root: &Path, deadline: Duration, probe: Probe) -> anyhow::Result<serde_json::Value> {
    use crate::ai_windows_exec::{spawn_codex_probe, supervise};
    let child = spawn_codex_probe(binary, root, matches!(probe, Probe::LoginStatus))
        .map_err(|_| anyhow::anyhow!("Cannot start offline Codex diagnostic"))?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let worker = tokio::spawn(supervise(child, deadline, tx));
    let result = rx.await.map_err(|_| anyhow::anyhow!("Offline Codex supervisor unavailable"))?;
    worker.await.map_err(|_| anyhow::anyhow!("Offline Codex supervisor failed"))?;
    let output = result.map_err(|_| anyhow::anyhow!("Offline Codex probe or cleanup failed"))?;
    checked_output(output, probe)
}

#[cfg(any(unix, windows))]
async fn offline_version(binary: &Path, root: &Path, deadline: Duration) -> anyhow::Result<String> {
    let result = isolated_probe(binary, root, deadline, Probe::Version).await?;
    result.as_str().map(str::to_owned).ok_or_else(|| anyhow::anyhow!("Invalid Codex version result"))
}

#[cfg(any(unix, windows))]
async fn run_login_check(binary: &Path, root: &Path) -> anyhow::Result<()> {
    let root = verify_login_root(root)?;
    // No existing project/workspace is accepted. The CLI may read its own
    // operator-managed configuration and credential store. No OS sandbox.
    anyhow::ensure!(std::fs::read_dir(root.join("work"))
        .map_err(|_| anyhow::anyhow!("Codex work directory unavailable"))?.next().is_none(),
        "Codex work directory must be empty");
    let cli_version = offline_version(binary, &root, version_probe_timeout()).await?;
    let root = verify_login_root(&root)?;
    anyhow::ensure!(std::fs::read_dir(root.join("work"))
        .map_err(|_| anyhow::anyhow!("Codex work directory unavailable"))?.next().is_none(),
        "Codex work directory must be empty");
    let status = isolated_probe(binary, &root, PROBE_TIMEOUT, Probe::LoginStatus).await?;
    println!("{}", serde_json::json!({
        "cli_version": cli_version,
        "credentials_checked": true,
        "credentials_present": status,
        "inference_verified": false
    }));
    Ok(())
}

#[cfg(any(unix, windows))]
async fn run_offline_check(binary: &Path, root: &Path) -> anyhow::Result<()> {
    let root = prepare_offline_root(root)?;
    let cli_version = offline_version(binary, &root, version_probe_timeout()).await?;
    println!("{}", serde_json::json!({
        "cli_version": cli_version,
        "credentials_checked": false,
        "inference_verified": false
    }));
    Ok(())
}

/// Explicit local operator command. No listener/database access, login,
/// logout, token extraction or inference. Raw child output is never printed.
pub async fn run_check(args: &[OsString]) -> anyhow::Result<()> {
    anyhow::ensure!(args.len() == 4 && args[0] == "--binary" &&
        (args[2] == "--offline-root" || args[2] == "--login-root"),
        "Usage: winkterm-rust codex-check --binary <absolute native Codex executable> (--offline-root <new absolute directory> | --login-root <existing private absolute directory>)");
    let binary = executable(Path::new(&args[1]))?;
    #[cfg(any(unix, windows))]
    {
        if args[2] == "--offline-root" {
            run_offline_check(&binary, Path::new(&args[3])).await
        } else {
            run_login_check(&binary, Path::new(&args[3])).await
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = binary;
        anyhow::bail!("Codex diagnostic is not supported on this platform");
    }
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
    fn version_probe_timeout_matches_runtime() {
        let timeout = version_probe_timeout();
        assert_eq!(PROBE_TIMEOUT, Duration::from_secs(10));
        #[cfg(not(all(target_os = "macos", target_arch = "x86_64")))]
        assert_eq!(timeout, PROBE_TIMEOUT);
        #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
        assert!(timeout == PROBE_TIMEOUT || timeout == Duration::from_secs(30));
        // Test-only expectation; never used to select the runtime deadline.
        if let Ok(expected) = std::env::var("WINKTERM_CI_EXPECT_VERSION_PROBE_SECONDS") {
            assert_eq!(timeout.as_secs(), expected.parse::<u64>().unwrap());
        }
    }

    #[test]
    fn version_is_bounded_and_does_not_echo_raw_output() {
        assert_eq!(version(b"codex-cli 0.123.4\n").unwrap(), "0.123.4");
        assert_eq!(version(b"codex-cli 0.123.4-alpha.1\n").unwrap(), "0.123.4-alpha.1");
        for bad in [b"secret".as_slice(), b"codex-cli 0.1.2\nsecret", b"codex-cli 0.1", b"codex-cli 0.1.2;"] {
            assert!(version(bad).is_err());
        }
        assert!(executable(Path::new("codex")).is_err());
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn failed_version_reports_only_numeric_exit_status() {
        for (exit_code, expected) in [
            (Some(7), "Offline Codex version check failed (exit code: Some(7))"),
            (None, "Offline Codex version check failed (exit code: None)"),
        ] {
            let output = crate::ai_local_exec::LocalOutput {
                exit_code,
                stdout: b"private stdout".to_vec(),
                stderr: b"private stderr".to_vec(),
            };
            assert_eq!(checked_output(output, Probe::Version).unwrap_err().to_string(), expected);
        }
    }

    #[cfg(unix)]
    #[test]
    fn supervisor_diagnostics_use_only_fixed_categories() {
        for (error, expected) in [
            ("Local command timed out", "Offline Codex probe timed out"),
            ("Local process group cleanup could not be verified", "Offline Codex process cleanup failed"),
            ("Local command wait failed", "Offline Codex process wait failed"),
            ("Local command output limit exceeded", "Offline Codex probe output limit exceeded"),
            ("private unexpected detail", "Offline Codex probe or cleanup failed"),
        ] {
            assert_eq!(unix_probe_failure(error).to_string(), expected);
        }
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
    // Linux concurrent test forks can briefly inherit an open-for-write
    // fixture descriptor before exec closes it. Retry only a rejected spawn
    // (ETXTBSY), never a probe that started, timed out or failed cleanup.
    #[cfg(unix)]
    async fn fixture_version(script: &Path, root: &Path, deadline: Duration) -> anyhow::Result<String> {
        for attempt in 0..=10 {
            let result = offline_version(script, root, deadline).await;
            #[cfg(target_os = "linux")]
            if attempt < 10 && result.as_ref().err().is_some_and(|error|
                error.to_string() == format!("Cannot start offline Codex diagnostic (OS error: Some({}))", libc::ETXTBSY))
            {
                tokio::time::sleep(Duration::from_millis(20)).await;
                continue;
            }
            let _ = attempt;
            return result;
        }
        unreachable!("bounded fixture attempts always return")
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn offline_version_fixed_args_environment_and_cleanup() {
        use std::os::unix::fs::PermissionsExt;
        let parent = std::env::temp_dir().join(format!("winkterm-offline-{}", uuid::Uuid::new_v4()));
        let root = prepare_offline_root(&parent).unwrap();
        assert!(prepare_offline_root(&parent).is_err());
        assert!(prepare_offline_root(Path::new("relative")).is_err());
        let script = root.join("fixture");
        std::fs::write(&script, r#"#!/bin/sh
[ "$#" = 1 ] && [ "$1" = "--version" ] || exit 7
[ "$PATH" = "/usr/bin:/bin:/usr/sbin:/sbin" ] || exit 8
[ "$HOME" = "$(dirname "$PWD")/home" ] || exit 9
[ "$CODEX_HOME" = "$(dirname "$PWD")/codex" ] || exit 10
[ "$TMPDIR" = "$(dirname "$PWD")/tmp" ] || exit 11
[ -z "${OPENAI_API_KEY+x}${WINKTERM_WEB_ACCESS_KEY+x}${SSH_AUTH_SOCK+x}" ] || exit 12
if read -r line; then exit 13; fi
printf 'codex-cli 0.123.4\n'
"#).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(fixture_version(&script, &root, Duration::from_secs(5)).await.unwrap(), "0.123.4");

        // Do not rewrite a previously executed inode. Each negative case
        // must fail for its expected reason, not an unrelated spawn failure.
        for (name, body, deadline, expected) in [
            ("nonzero", "#!/bin/sh\nprintf 'codex-cli 0.123.4\\n'; exit 7\n",
                Duration::from_secs(5), "Offline Codex version check failed (exit code: Some(7))"),
            ("overflow", "#!/bin/sh\nhead -c 9000 /dev/zero >&2; printf 'codex-cli 0.123.4\\n'\n",
                Duration::from_secs(5), "Codex diagnostic output limit exceeded"),
            ("timeout", "#!/bin/sh\nexec sleep 10\n",
                Duration::from_millis(200), "Offline Codex probe timed out"),
        ] {
            let script = root.join(name);
            std::fs::write(&script, body).unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(fixture_version(&script, &root, deadline).await.unwrap_err().to_string(), expected);
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn offline_windows_version_private_root_and_fixed_probe() {
        let binary = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target").join("codex-windows-fixture.exe");
        let root = std::env::temp_dir().join(format!("winkterm-offline-{}", uuid::Uuid::new_v4()));
        let root = prepare_offline_root(&root).unwrap();
        assert!(prepare_offline_root(&root).is_err());
        assert!(prepare_offline_root(Path::new("relative")).is_err());
        assert_eq!(offline_version(&binary, &root, Duration::from_secs(10)).await.unwrap(), "0.123.4");
        // The trusted synthetic executable selects failure cases by marker in
        // the private working directory; production argv stays fixed.
        for mode in ["error", "overflow", "timeout"] {
            std::fs::write(root.join("work").join("mode"), mode).unwrap();
            let deadline = if mode == "timeout" { Duration::from_millis(300) }
                else { Duration::from_secs(10) };
            assert!(offline_version(&binary, &root, deadline).await.is_err());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn login_status_is_sanitized_and_nonzero_is_unknown() {
        use crate::ai_local_exec::LocalOutput;
        for (exit, expected) in [(Some(0), serde_json::json!(true)), (Some(1), serde_json::Value::Null),
            (Some(7), serde_json::Value::Null)] {
            let output = LocalOutput {exit_code: exit, stdout: b"private account detail".to_vec(),
                stderr: b"private diagnostic".to_vec()};
            assert_eq!(checked_output(output, Probe::LoginStatus).unwrap(), expected);
        }
        for output in [LocalOutput {exit_code: None, stdout: vec![], stderr: vec![]},
            LocalOutput {exit_code: Some(0), stdout: vec![0;MAX_PROBE_OUTPUT+1], stderr: vec![]}] {
            assert!(checked_output(output, Probe::LoginStatus).is_err());
        }
    }

    #[tokio::test]
    async fn implicit_legacy_login_rejected() {
        assert!(run_check(&["--binary".into(), "/not-used".into()]).await.is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn isolated_login_status_rechecks_private_root() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = prepare_offline_root(&std::env::temp_dir().join(format!("winkterm-login-{}", uuid::Uuid::new_v4()))).unwrap();
        assert_eq!(verify_login_root(&root).unwrap(), root);
        let script = root.join("fixture");
        std::fs::write(&script, r#"#!/bin/sh
[ "$#" = 2 ] && [ "$1" = login ] && [ "$2" = status ] || exit 7
[ "$CODEX_HOME" = "$(dirname "$PWD")/codex" ] || exit 8
[ -z "${OPENAI_API_KEY+x}${CODEX_ACCESS_TOKEN+x}${SSH_AUTH_SOCK+x}" ] || exit 9
if read -r line; then exit 10; fi
printf 'private synthetic login diagnostic'
"#).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(isolated_probe(&script, &root, Duration::from_secs(5), Probe::LoginStatus).await.unwrap(), serde_json::json!(true));
        std::fs::set_permissions(root.join("codex"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(verify_login_root(&root).is_err());
        std::fs::set_permissions(root.join("codex"), std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::remove_dir(root.join("work")).unwrap();
        symlink(root.join("tmp"), root.join("work")).unwrap();
        assert!(verify_login_root(&root).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn isolated_windows_login_status_rechecks_root() {
        let binary = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target").join("codex-windows-fixture.exe");
        let root = prepare_offline_root(&std::env::temp_dir().join(format!("winkterm-login-{}", uuid::Uuid::new_v4()))).unwrap();
        assert_eq!(verify_login_root(&root).unwrap(), root);
        assert_eq!(isolated_probe(&binary, &root, Duration::from_secs(10), Probe::LoginStatus).await.unwrap(), serde_json::json!(true));
        std::fs::remove_dir(root.join("work")).unwrap();
        assert!(verify_login_root(&root).is_err());
        // This newly created directory inherits its ACL rather than having
        // an explicitly protected DACL, and must not be accepted.
        std::fs::create_dir(root.join("work")).unwrap();
        assert!(verify_login_root(&root).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
