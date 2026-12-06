//! Protocol-only fixture Worker. It does not execute tools or spawn children.
use std::io::{self, Read, Write};
use winkterm_rust::worker_protocol::{encode_frame, FrameDecoder, MAX_READ_CHUNK_BYTES};
fn main()->Result<(),Box<dyn std::error::Error>>{
 let ready=serde_json::json!({"protocol":"winkterm.agent-worker","version":1,"kind":"event","message_id":"fixture-ready","run_id":"fixture-run","sequence":1,"sent_at":"1970-01-01T00:00:00Z","payload":{"event":"worker.ready","worker_version":env!("CARGO_PKG_VERSION"),"capabilities":[]}});
 let frame=encode_frame(&serde_json::to_vec(&ready)?)?;
 let mut stdout=io::stdout().lock(); stdout.write_all(&frame)?; stdout.flush()?;
 let mut decoder=FrameDecoder::new(); let mut stdin=io::stdin().lock(); let mut buffer=[0u8;MAX_READ_CHUNK_BYTES];
 loop{let n=stdin.read(&mut buffer)?;if n==0{decoder.finish()?;break;}let _=decoder.feed(&buffer[..n])?;}
 Ok(())
}
