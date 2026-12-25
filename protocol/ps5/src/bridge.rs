//! Loopback bridge from the payload (engine side) to the native app title.
//!
//! The title connects to TCP 9956 on the console loopback. The payload greets
//! ("NJPS5-BRIDGE-1") and then answers each line the title sends with
//! "PONG <counter> <line>". Bring-up probe for the two-process design: the
//! title owns display, decode, audio and pad; the payload owns the engine.

use crate::phase1::Say;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;

pub const BRIDGE_PORT: u16 = 9956;
pub const GREETING: &str = "NJPS5-BRIDGE-1";

pub fn start(say: &Say) -> Arc<AtomicU64> {
    let served = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&served);
    let say = Arc::clone(say);
    let _ = thread::Builder::new().name("bridge".into()).spawn(move || {
        let listener = match TcpListener::bind(("0.0.0.0", BRIDGE_PORT)) {
            Ok(l) => l,
            Err(e) => {
                say(&format!("bridge: bind {BRIDGE_PORT} failed: {e}"));
                return;
            }
        };
        say(&format!("bridge: listening on {BRIDGE_PORT}"));
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let n = counter.fetch_add(1, Ordering::Relaxed) + 1;
            let peer = stream
                .peer_addr()
                .map(|a| a.to_string())
                .unwrap_or_default();
            say(&format!("bridge: client {n} from {peer}"));
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));
            if stream.write_all(format!("{GREETING}\n").as_bytes()).is_err() {
                continue;
            }
            let Ok(clone) = stream.try_clone() else { continue };
            let mut reader = BufReader::new(clone);
            let mut line = String::new();
            let mut pongs = 0u64;
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                pongs += 1;
                let out = format!("PONG {pongs} {}\n", line.trim());
                if stream.write_all(out.as_bytes()).is_err() {
                    break;
                }
            }
            say(&format!("bridge: client {n} closed after {pongs} lines"));
        }
    });
    served
}
