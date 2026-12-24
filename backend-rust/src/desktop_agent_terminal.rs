//! Unix-only actual vendor TUI, not a shell or a simulated CLI. All bytes
//! originate in the explicitly opened local UI's terminal/input; no automatic
//! approval handling. Bounded memory, output replay and disconnect lease.
use std::{collections::VecDeque, path::Path, sync::{Arc,Mutex}, time::{Duration,Instant}};
use base64::Engine;
use serde::Serialize;

const MAX_REPLAY:usize=128*1024;
const MAX_PENDING:usize=16*1024;
const MAX_INPUT:usize=4096;
const LEASE:Duration=Duration::from_secs(20);
const LIMIT:Duration=Duration::from_secs(30*60);

#[derive(Default)]
struct Buffer {
    output:VecDeque<u8>, offset:u64, input:VecDeque<u8>,
    // No credentials in logs. The operator sees the same live vendor UI.
    cancelled:bool, active:bool, outcome:&'static str,
}
pub(super) struct Tui {
    buffer:Mutex<Buffer>,
    seen:Mutex<Instant>,
}
#[derive(Serialize)]
pub(super) struct Frame {
    pub offset:u64, pub next:u64, pub data:String, pub active:bool, pub outcome:&'static str,
}
impl Tui {
    pub(super) fn new()->Self {
        Self{buffer:Mutex::new(Buffer{active:true,outcome:"running",..Buffer::default()}),seen:Mutex::new(Instant::now())}
    }
    fn lock(&self)->std::sync::MutexGuard<'_,Buffer>{self.buffer.lock().unwrap_or_else(|e|e.into_inner())}
    pub(super) fn cancel(&self){self.lock().cancelled=true;}
    pub(super) fn input(&self,text:String)->bool{
        let bytes=text.into_bytes();
        if bytes.is_empty()||bytes.len()>MAX_INPUT{return false;}
        let mut buffer=self.lock();
        if !buffer.active||buffer.cancelled||bytes.len()>MAX_PENDING.saturating_sub(buffer.input.len()){return false;}
        buffer.input.extend(bytes);
        true
    }
    pub(super) fn frame(&self,after:u64)->Frame{
        *self.seen.lock().unwrap_or_else(|e|e.into_inner())=Instant::now();
        let b=self.lock();
        let next=b.offset+b.output.len() as u64;
        let offset=after.clamp(b.offset,next);
        let data:Vec<u8>=b.output.iter().skip((offset-b.offset)as usize).copied().collect();
        Frame{offset,next,data:base64::engine::general_purpose::STANDARD.encode(data),active:b.active,outcome:b.outcome}
    }
    pub(super) fn outcome(&self)->&'static str{self.lock().outcome}
    fn push(&self,bytes:&[u8]){
        let mut b=self.lock();
        b.output.extend(bytes);
        while b.output.len()>MAX_REPLAY{b.output.pop_front();b.offset+=1;}
    }
    fn stopping(&self,started:Instant)->Option<&'static str>{
        if self.lock().cancelled { return Some("cancelled"); }
        if self.seen.lock().unwrap_or_else(|e|e.into_inner()).elapsed()>LEASE { return Some("disconnected"); }
        if started.elapsed()>LIMIT { return Some("timeout"); }
        None
    }
    fn finish(&self,outcome:&'static str){
        let mut b=self.lock();
        b.active=false;b.outcome=outcome;b.input.clear();
    }
}

#[cfg(any(target_os="linux",target_os="macos"))]
pub(super) fn launch(
    binary:&Path, args:&[String], cwd:&Path, dir:&Path, tui:Arc<Tui>,
    done:impl FnOnce(&'static str)+Send+'static,
)->anyhow::Result<()>{
    use portable_pty::{native_pty_system,CommandBuilder,PtySize};
    let pair=native_pty_system().openpty(PtySize{rows:26,cols:90,pixel_width:0,pixel_height:0})?;
    let mut command=CommandBuilder::new(binary);
    command.args(args);command.cwd(cwd);command.env_clear();
    command.env("PATH","/usr/bin:/bin:/usr/sbin:/sbin");
    command.env("TERM","xterm-256color");
    command.env("HOME",dir.join("home"));
    command.env("CODEX_HOME",dir.join("codex"));
    command.env("CLAUDE_CONFIG_DIR",dir.join("config").join("claude"));
    command.env("XDG_CONFIG_HOME",dir.join("config"));
    command.env("XDG_CACHE_HOME",dir.join("cache"));
    command.env("XDG_DATA_HOME",dir.join("data"));
    command.env("TMPDIR",dir.join("tmp"));
    let master=pair.master;
    let fd=master.as_raw_fd().ok_or_else(||anyhow::anyhow!("PTY file descriptor unavailable"))?;
    // Nonblocking master. Only the worker ever accesses it, no independent
    // unbounded pipes or UI-side process handles.
    let flags=unsafe{libc::fcntl(fd,libc::F_GETFL)};
    anyhow::ensure!(flags>=0&&unsafe{libc::fcntl(fd,libc::F_SETFL,flags|libc::O_NONBLOCK)}==0,"PTY nonblocking mode unavailable");
    let mut child=pair.slave.spawn_command(command)?;
    drop(pair.slave);
    let pid=match child.process_id().and_then(|p|libc::pid_t::try_from(p).ok()).filter(|p|*p>1) {
        Some(pid)=>pid,
        None=>{let _=child.kill();let _=child.wait();anyhow::bail!("PTY process identity unavailable")}
    };
    // portable-pty established setsid and controlling terminal before exec.
    // Never reuse a numeric pid after reaping the leader.
    let runtime=tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move||{
        let _master=master;
        let started=Instant::now();
        let mut read=[0u8;4096];
        let outcome=loop{
            if let Some(reason)=tui.stopping(started){break reason;}
            // Read at most one bounded chunk each iteration, so noisy
            // output cannot starve cancellation and disconnect checks.
            let n=unsafe{libc::read(fd,read.as_mut_ptr().cast(),read.len())};
            if n>0 {tui.push(&read[..n as usize]);}
            else if n<0 {
                let e=std::io::Error::last_os_error().raw_os_error();
                if !matches!(e,Some(libc::EAGAIN)|Some(libc::EINTR)|Some(libc::EIO)){break "failed";}
            }
            let input:Vec<u8>={tui.lock().input.iter().take(MAX_INPUT).copied().collect()};
            if !input.is_empty(){
                let n=unsafe{libc::write(fd,input.as_ptr().cast(),input.len())};
                if n>0 {tui.lock().input.drain(..n as usize);}
                else if n<0 {
                    let e=std::io::Error::last_os_error().raw_os_error();
                    if !matches!(e,Some(libc::EAGAIN)|Some(libc::EINTR)){break "failed";}
                }
            }
            match crate::ai_local_exec::poll_unreaped(pid){
                Ok(true)=>break "exited",
                Ok(false)=>{},
                Err(_)=>break "failed",
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        // Verify same process-group cleanup before reaping. No promise of
        // containing deliberately detached sessions or vendor background jobs.
        let cleaned=runtime.block_on(crate::ai_local_exec::cleanup_pinned_group(pid));
        if cleaned.is_err(){let _=child.kill();}
        let status=child.wait();
        let outcome=if cleaned.is_err()||status.is_err(){"cleanup_failed"}
            else if outcome=="exited"{
                if status.is_ok_and(|s|s.success()){"completed"}else{"failed"}
            }else{outcome};
        tui.finish(outcome);
        done(outcome);
    });
    Ok(())
}
#[cfg(not(any(target_os="linux",target_os="macos")))]
pub(super) fn launch(
    _binary:&Path,_args:&[String],_cwd:&Path,_dir:&Path,_tui:Arc<Tui>,
    _done:impl FnOnce(&'static str)+Send+'static,
)->anyhow::Result<()>{anyhow::bail!("Native agent PTY unavailable on this platform")}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn bounded_replay_input_and_lease(){
        let tui=Tui::new();
        tui.push(&vec![b'a';MAX_REPLAY+8]);
        let f=tui.frame(0);assert_eq!(f.offset,8);assert_eq!(f.next,(MAX_REPLAY+8)as u64);
        for _ in 0..4{assert!(tui.input("x".repeat(MAX_INPUT)));}
        assert!(!tui.input("x".into()));
        *tui.seen.lock().unwrap()=Instant::now()-LEASE-Duration::from_secs(1);
        assert_eq!(tui.stopping(Instant::now()),Some("disconnected"));
    }
    #[cfg(any(target_os="linux",target_os="macos"))]
    #[tokio::test]
    async fn real_pty_direct_input_and_cancel(){
        let dir=std::env::temp_dir().join(format!("winkterm-pty-test-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let tui=Arc::new(Tui::new());
        let (tx,rx)=tokio::sync::oneshot::channel();
        launch(Path::new("/bin/sh"),&["-c".into(),"test -t 0 && test -t 1 || exit 20; printf 'ready\\n'; read line; test \"$line\" = hello || exit 21; printf 'received\\n'; (while [ ! -f release ]; do sleep 0.05; done; printf bad > late) & wait".into()],
            &dir,&dir,tui.clone(),move|state|{let _=tx.send(state);}).unwrap();
        async fn wait_for(tui:&Tui,needle:&[u8]){
            tokio::time::timeout(Duration::from_secs(4),async{
                loop{let f=tui.frame(0);if base64::engine::general_purpose::STANDARD.decode(f.data).unwrap().windows(needle.len()).any(|s|s==needle){break;}tokio::time::sleep(Duration::from_millis(20)).await;}
            }).await.unwrap();
        }
        wait_for(&tui,b"ready").await;
        assert!(tui.input("hello\n".into()));
        wait_for(&tui,b"received").await;
        tui.cancel();
        assert_eq!(tokio::time::timeout(Duration::from_secs(5),rx).await.unwrap().unwrap(),"cancelled");
        std::fs::write(dir.join("release"),b"yes").unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!dir.join("late").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
