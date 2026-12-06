//! Protocol-only fixture Worker. No tools or network activity.
//! The spawn-descendant mode exists solely to test native process-group/job cleanup.
use std::{
    io::{self, Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use winkterm_rust::worker_protocol::{encode_frame, FrameDecoder, MAX_READ_CHUNK_BYTES};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().unwrap_or_else(|| "normal".into());
    let mode = mode.to_str().ok_or("invalid fixture mode")?;
    if args.next().is_some() {
        return Err("unexpected fixture argument".into());
    }

    if mode == "descendant" {
        std::fs::write("descendant-ready", b"ready")?;
        loop {
            if Path::new("release").exists() {
                std::fs::write("marker", b"late")?;
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    match mode {
        "exit-before-ready" => std::process::exit(7),
        "truncated-frame" => {
            let mut stdout = io::stdout().lock();
            stdout.write_all(&[0, 0, 0, 5, b'{'])?;
            stdout.flush()?;
            return Ok(());
        }
        "normal" | "exit-after-ready" | "stderr-overflow" | "stall-after-ready" | "spawn-descendant" => {}
        _ => return Err("unknown fixture mode".into()),
    }

    let ready = serde_json::json!({
        "protocol": "winkterm.agent-worker",
        "version": 1,
        "kind": "event",
        "message_id": "fixture-ready",
        "run_id": "fixture-run",
        "sequence": 1,
        "sent_at": "1970-01-01T00:00:00Z",
        "payload": {
            "event": "worker.ready",
            "worker_version": env!("CARGO_PKG_VERSION"),
            "capabilities": []
        }
    });
    let frame = encode_frame(&serde_json::to_vec(&ready)?)?;
    {
        let mut stdout = io::stdout().lock();
        stdout.write_all(&frame)?;
        stdout.flush()?;
    }

    match mode {
        "exit-after-ready" => std::process::exit(7),
        "stderr-overflow" => {
            let mut stderr = io::stderr().lock();
            stderr.write_all(&[b'x'; 8192])?;
            stderr.flush()?;
        }
        "stall-after-ready" => {
            std::fs::write("ready", b"ready")?;
            // Deterministic failure fixture. No child processes are created.
            loop {
                std::thread::park();
            }
        }
        "spawn-descendant" => {
            let executable = std::env::current_exe()?;
            let mut child = Command::new(executable)
                .arg("descendant")
                .current_dir(std::env::current_dir()?)
                .env_clear()
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            let deadline = Instant::now() + Duration::from_secs(5);
            while !Path::new("descendant-ready").exists() {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    return Err("descendant fixture did not become ready".into());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            // Dropping Child deliberately leaves it under the parent group/job.
            drop(child);
        }
        _ => {}
    }

    let mut decoder = FrameDecoder::new();
    let mut stdin = io::stdin().lock();
    let mut buffer = [0u8; MAX_READ_CHUNK_BYTES];
    loop {
        let n = stdin.read(&mut buffer)?;
        if n == 0 {
            decoder.finish()?;
            break;
        }
        let _ = decoder.feed(&buffer[..n])?;
    }
    Ok(())
}
