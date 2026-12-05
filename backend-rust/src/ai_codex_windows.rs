//! Native Windows offline Codex process fixtures. Never part of release builds.
use crate::{ai_codex::TextTurn, ai_windows_exec::{spawn_codex_fixture, supervise}, ai_local_exec::LocalOutput};
use std::{path::PathBuf,time::Duration};
use tokio::sync::oneshot;

struct Fixture { root: PathBuf, binary: PathBuf }
impl Fixture {
    fn new() -> Self {
        // CI builds the native fixture from checked-in Rust source.
        let binary = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("codex-windows-fixture.exe");
        assert!(binary.is_file(), "Build the native Codex fixture first");
        let root = std::env::temp_dir().join(format!("winkterm-codex-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        Self {root,binary}
    }
    fn start(&self, mode: &str, timeout: Duration)
        -> (oneshot::Receiver<Result<LocalOutput,&'static str>>,tokio::task::JoinHandle<()>) {
        let child = spawn_codex_fixture(&self.binary,&self.root,mode).unwrap();
        let (tx,rx) = oneshot::channel();
        let worker = tokio::spawn(supervise(child,timeout,tx));
        (rx,worker)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); }
}
fn answer(output: LocalOutput) -> Result<String,&'static str> {
    let mut parser = TextTurn::default();
    for line in output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout).split(|b| *b == b'\n') {
        parser.line(line)?;
    }
    parser.finish(output.exit_code == Some(0))
}

#[tokio::test]
async fn native_fixture_arguments_stdin_environment_and_jsonl() {
    let fixture = Fixture::new();
    let (rx,worker) = fixture.start("ok",Duration::from_secs(10));
    let output = rx.await.unwrap().unwrap();
    worker.await.unwrap();
    assert_eq!(output.stderr,b"private diagnostic");
    assert_eq!(answer(output).unwrap(),"OK");
}

#[tokio::test]
async fn native_fixture_error_tool_overflow_and_timeout() {
    for mode in ["error","tool","overflow","timeout"] {
        let fixture = Fixture::new();
        let timeout = if mode == "timeout" {Duration::from_millis(300)} else {Duration::from_secs(10)};
        let (rx,worker) = fixture.start(mode,timeout);
        let result = rx.await.unwrap();
        worker.await.unwrap();
        match mode {
            "error" | "tool" => assert!(answer(result.unwrap()).is_err()),
            "overflow" => assert!(matches!(result,Err("Local command output limit exceeded"))),
            "timeout" => assert!(matches!(result,Err("Local command timed out"))),
            _ => unreachable!(),
        }
    }
}

#[tokio::test]
async fn native_fixture_cancel_terminates_descendant() {
    let fixture = Fixture::new();
    let (rx,worker) = fixture.start("cancel",Duration::from_secs(20));
    let work = fixture.root.join("work");
    tokio::time::timeout(Duration::from_secs(10),async {
        while !work.join("ready").exists() {tokio::time::sleep(Duration::from_millis(20)).await;}
    }).await.unwrap();
    drop(rx);
    tokio::time::timeout(Duration::from_secs(10),worker).await.unwrap().unwrap();
    std::fs::write(work.join("release"),b"release").unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!work.join("marker").exists());
}
