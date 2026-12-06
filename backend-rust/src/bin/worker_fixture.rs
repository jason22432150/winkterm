//! Protocol-only fixture Worker. No tools, descendants or network activity.
use std::io::{self, Read, Write};
use winkterm_rust::worker_protocol::{encode_frame, FrameDecoder, MAX_READ_CHUNK_BYTES};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().unwrap_or_else(|| "normal".into());
    let mode = mode.to_str().ok_or("invalid fixture mode")?;
    if args.next().is_some() {
        return Err("unexpected fixture argument".into());
    }
    match mode {
        "exit-before-ready" => std::process::exit(7),
        "truncated-frame" => {
            let mut stdout = io::stdout().lock();
            stdout.write_all(&[0, 0, 0, 5, b'{'])?;
            stdout.flush()?;
            return Ok(());
        }
        "normal" | "exit-after-ready" | "stderr-overflow" | "stall-after-ready" => {}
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
            // Deterministic failure fixture. No child processes are created.
            loop {
                std::thread::park();
            }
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
