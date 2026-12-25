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

#[tokio::test]
async fn native_codex_app_server_has_duplex_stdio_private_root_and_verified_cleanup() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use crate::ai_windows_exec::{prepare_codex_root, spawn_codex_app_server};
    let fixture=Fixture::new();
    let root=prepare_codex_root(&fixture.root.join("account")).unwrap();
    let cwd=root.join("tmp").join("isolated");
    crate::ai_windows_exec::prepare_private_directory(&cwd).unwrap();
    let mut process=spawn_codex_app_server(&fixture.binary,&root,&cwd).unwrap();
    let (mut input,mut output,stderr)=process.take_pipes().unwrap();
    input.write_all(b"HELLO\n").await.unwrap();
    input.flush().await.unwrap();
    let mut reply=[0u8; 7];
    // Rust stdio uses LF on Windows too.
    tokio::time::timeout(Duration::from_secs(10),output.read_exact(&mut reply[..6])).await.unwrap().unwrap();
    assert_eq!(&reply[..6],b"WORLD\n");
    tokio::time::timeout(Duration::from_secs(10),async {
        while !cwd.join("ready").exists(){tokio::time::sleep(Duration::from_millis(20)).await;}
    }).await.unwrap();
    drop((input,output,stderr));
    process.cleanup().await.unwrap();
    std::fs::write(cwd.join("release"),b"release").unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!cwd.join("marker").exists());
}

#[tokio::test]
async fn windows_codex_chat_rpc_delivers_only_verified_final_answer() {
    use crate::ai_windows_exec::{prepare_codex_root,prepare_private_directory,spawn_codex_app_server};
    use crate::ai_local_exec::desktop_codex_rpc::chat_process;
    let fixture=Fixture::new();
    let root=prepare_codex_root(&fixture.root.join("account")).unwrap();
    let cwd=prepare_private_directory(&root.join("tmp").join("isolated")).unwrap();
    let process=spawn_codex_app_server(&fixture.binary,&root,&cwd).unwrap();
    let (_cancel, receiver)=oneshot::channel();
    let identity=std::sync::Arc::new(std::sync::Mutex::new(None));
    let answer=tokio::time::timeout(Duration::from_secs(15),chat_process(process,
        Some("fixture-model".into()),"Offline fixture".into(),receiver,identity.clone())).await.unwrap().unwrap();
    assert_eq!(answer,"NATIVE-FIXTURE");
    assert!(identity.lock().unwrap().is_some());
    assert!(cwd.join("ready").exists());
    std::fs::write(cwd.join("release"),b"release").unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!cwd.join("marker").exists());
}
