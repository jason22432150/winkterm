//! Offline fixture for the future Codex invocation boundary.
//! Compiled only for Unix tests. No real CLI, account, or remote execution.
use crate::{ai_codex::{executable, TextTurn}, ai_local_exec::{spawn_group, supervise_group, LocalOutput}};
use std::{path::{Path, PathBuf}, process::Stdio, time::Duration};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use tokio::sync::oneshot;

const FIXTURE_PROMPT: &str = "Reply with the word OK only.";
const ARGS: &[&str] = &["--ask-for-approval", "never", "exec", "--json",
    "--sandbox", "read-only", "--skip-git-repo-check", "-"];

fn private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().mode(0o700).create(path)
}

/// A private, empty fixture root supplied by the test harness. Not a security
/// sandbox; HOME and cwd do not restrict what the OS account can read.
fn prepare(binary: &Path, root: &Path) -> anyhow::Result<tokio::process::Command> {
    let binary = executable(binary)?;
    anyhow::ensure!(root.is_absolute(), "Absolute fixture root required");
    let metadata = std::fs::symlink_metadata(root)?;
    anyhow::ensure!(metadata.is_dir() && metadata.permissions().mode() & 0o077 == 0 &&
        metadata.uid() == unsafe { libc::geteuid() }, "Private fixture root required");
    let root = root.canonicalize()?;
    anyhow::ensure!(std::fs::read_dir(&root)?.next().is_none(), "Empty fixture root required");
    let home = root.join("home");
    let codex_home = root.join("codex");
    let work = root.join("work");
    let temp = root.join("tmp");
    for path in [&home,&codex_home,&work,&temp] { private_dir(path)?; }
    let mut command = tokio::process::Command::new(binary);
    command.args(ARGS).current_dir(work)
        .env_clear().env("PATH","/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HOME",home).env("CODEX_HOME",codex_home).env("TMPDIR",temp)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    Ok(command)
}

fn start(command: tokio::process::Command, timeout: Duration)
    -> Result<(oneshot::Receiver<Result<LocalOutput, &'static str>>, tokio::task::JoinHandle<()>), &'static str>
{
    let group = spawn_group(command).map_err(|_| "Cannot start independent local command")?;
    let (tx,rx) = oneshot::channel();
    let worker = tokio::spawn(supervise_group(group,timeout,tx,Some(FIXTURE_PROMPT.as_bytes().to_vec())));
    Ok((rx,worker))
}

fn answer(output: LocalOutput) -> Result<String, &'static str> {
    let mut parser = TextTurn::default();
    for line in output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout).split(|b| *b == b'\n') {
        parser.line(line)?;
    }
    parser.finish(output.exit_code == Some(0))
}

struct Fixture { root: PathBuf, binary: PathBuf }
impl Fixture {
    fn new(script: &str) -> Self {
        let root = std::env::temp_dir().join(format!("winkterm-codex-{}",uuid::Uuid::new_v4()));
        private_dir(&root).unwrap();
        let binary = root.join("fake-codex");
        std::fs::write(&binary, format!("#!/bin/sh\nset -eu\n{script}\n")).unwrap();
        std::fs::set_permissions(&binary,std::fs::Permissions::from_mode(0o700)).unwrap();
        Self {root,binary}
    }
    fn command(&self) -> tokio::process::Command {
        let run = self.root.join("run");
        private_dir(&run).unwrap();
        prepare(&self.binary,&run).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); }
}

const EVENTS: &str = r#"printf '%s\n' '{"type":"thread.started","thread_id":"fixture"}' '{"type":"turn.started"}' '{"type":"item.completed","item":{"type":"agent_message","text":"OK"}}' '{"type":"turn.completed"}'"#;

#[tokio::test]
async fn fixed_argv_stdin_environment_and_jsonl() {
    let fixture = Fixture::new(&format!(r#"
test "$#" -eq 8
test "$*" = '--ask-for-approval never exec --json --sandbox read-only --skip-git-repo-check -' || exit 11
test "${{WINKTERM_WEB_ACCESS_KEY-unset}}" = unset
test "${{OPENAI_API_KEY-unset}}" = unset
test "${{SSH_AUTH_SOCK-unset}}" = unset
test "${{HTTPS_PROXY-unset}}" = unset
test "$PWD" = "$(dirname "$HOME")/work"
test "$CODEX_HOME" = "$(dirname "$HOME")/codex"
test "$TMPDIR" = "$(dirname "$HOME")/tmp"
test "$(cat)" = 'Reply with the word OK only.'
printf 'private diagnostic' >&2
{EVENTS}
"#));
    let output = start(fixture.command(),Duration::from_secs(5)).unwrap().0.await.unwrap().unwrap();
    assert_eq!(output.stderr,b"private diagnostic");
    assert_eq!(answer(output).unwrap(),"OK");
}

#[tokio::test]
async fn rejects_nonzero_exit_tool_event_overflow_and_timeout() {
    // Consume the complete stdin prompt before intentionally exiting.
    // Otherwise a fast fixture can close the pipe before the supervisor
    // writes, testing a broken pipe instead of the intended exit status.
    for (script, expected_exit) in [
        (format!("test \"$(cat)\" = 'Reply with the word OK only.'\n{EVENTS}\nexit 7"), 7),
        ("cat >/dev/null; printf '%s\\n' '{\"type\":\"thread.started\",\"thread_id\":\"fixture\"}' '{\"type\":\"turn.started\"}' '{\"type\":\"item.started\",\"item\":{\"type\":\"command_execution\"}}'".to_owned(), 0),
    ] {
        let fixture = Fixture::new(&script);
        let (rx, worker) = start(fixture.command(),Duration::from_secs(5)).unwrap();
        let output = rx.await.unwrap().unwrap();
        worker.await.unwrap();
        assert_eq!(output.exit_code, Some(expected_exit));
        assert!(answer(output).is_err());
    }
    let fixture = Fixture::new("cat >/dev/null; head -c 32769 /dev/zero");
    assert!(matches!(start(fixture.command(),Duration::from_secs(5)).unwrap().0.await.unwrap(),
        Err("Local command output limit exceeded")));
    let fixture = Fixture::new("cat >/dev/null; exec sleep 10");
    assert!(matches!(start(fixture.command(),Duration::from_millis(100)).unwrap().0.await.unwrap(),
        Err("Local command timed out")));
}

#[tokio::test]
async fn cancellation_terminates_fixture_group() {
    let fixture = Fixture::new("cat >/dev/null; (printf ready > ready; while [ ! -f release ]; do sleep 0.05; done; printf late > marker) & wait");
    let (rx,worker) = start(fixture.command(),Duration::from_secs(5)).unwrap();
    let work = fixture.root.join("run/work");
    tokio::time::timeout(Duration::from_secs(3),async {
        while !work.join("ready").exists() { tokio::time::sleep(Duration::from_millis(20)).await; }
    }).await.unwrap();
    drop(rx);
    tokio::time::timeout(Duration::from_secs(5),worker).await.unwrap().unwrap();
    std::fs::write(work.join("release"),b"release").unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!work.join("marker").exists());
}

#[test]
fn rejects_nonempty_or_public_root() {
    let fixture = Fixture::new("exit 0");
    assert!(prepare(&fixture.binary,&fixture.root).is_err());
    let run = fixture.root.join("public");
    private_dir(&run).unwrap();
    std::fs::set_permissions(&run,std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(prepare(&fixture.binary,&run).is_err());
}
