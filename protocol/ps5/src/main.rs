//! Nightjar for PS5 — phase 0 payload.
//!
//! Links the streaming engine for `x86_64-sie-ps5-std` and proves the pieces the engine
//! depends on start on the console before any PS5 platform code exists:
//! - Rust's FreeBSD `std` starts and gives working threads (ps5-std-rt glue is linked);
//! - `ring::SystemRandom` fills through `getrandom`, which the PS5 kernel lacks and
//!   ps5-std-rt provides over `arc4random_buf`;
//! - a rustls `ClientConfig` with the webpki root store builds (the engine's HTTPS path);
//! - `nightjar_core::session::now_us()` is callable.
//!
//! Results go three ways: to stdout (the ELF loader's socket when there is one), to a
//! system toast, and to a one-shot HTTP server on port 9955 so a PC on the LAN can read
//! them even when the loader gives the payload no usable socket:
//!   curl http://<ps5-ip>:9955

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use ps5_std_rt as _;
use ring::rand::SecureRandom;

const REPORT_PORT: u16 = 9955;

#[repr(C)]
struct NotifyRequest {
    useless1: [u8; 45],
    message: [u8; 3075],
}

fn toast(text: &str) {
    unsafe extern "C" {
        fn sceKernelSendNotificationRequest(
            msg_type: i32,
            req: *mut NotifyRequest,
            size: usize,
            flags: i32,
        ) -> i32;
    }
    let mut req = NotifyRequest { useless1: [0; 45], message: [0; 3075] };
    let bytes = text.as_bytes();
    let n = bytes.len().min(req.message.len() - 1);
    req.message[..n].copy_from_slice(&bytes[..n]);
    unsafe {
        sceKernelSendNotificationRequest(0, &mut req, std::mem::size_of::<NotifyRequest>(), 0);
    }
}

fn say(report: &mut String, line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
    report.push_str(line);
    report.push('\n');
}

fn main() {
    let mut report = String::new();
    say(&mut report, &format!("nightjar-ps5 {} (phase 0)", env!("CARGO_PKG_VERSION")));

    // 1. std and threads through ps5-std-rt.
    let sum: u64 = (0..1_000_000u64).sum();
    say(&mut report, &format!("std ok: sum={sum}"));

    // 2. ring's SystemRandom (getrandom over arc4random_buf).
    let rng = ring::rand::SystemRandom::new();
    let mut buf = [0u8; 16];
    match rng.fill(&mut buf) {
        Ok(()) => say(
            &mut report,
            &format!(
                "ring SystemRandom ok: {:02x}{:02x}{:02x}{:02x}...",
                buf[0], buf[1], buf[2], buf[3]
            ),
        ),
        Err(e) => say(&mut report, &format!("ring SystemRandom FAILED: {e:?}")),
    }

    // 3. rustls client config with the engine's root store.
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let _cfg = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    say(&mut report, "rustls client config ok");

    // 4. the engine itself: clock.
    let now = nightjar_core::session::now_us();
    say(&mut report, &format!("nightjar-core ok: now_us={now}"));

    say(&mut report, "phase 0 done");
    toast(&report);

    // 5. Serve the report to the first LAN client; exit after 60 s either way.
    let shared = Arc::new(Mutex::new(report));
    let for_thread = Arc::clone(&shared);
    thread::spawn(move || {
        let listener = match TcpListener::bind(("0.0.0.0", REPORT_PORT)) {
            Ok(l) => l,
            Err(e) => {
                let mut r = for_thread.lock().unwrap();
                let _ = writeln!(r, "report server bind failed: {e}");
                return;
            }
        };
        if let Ok((mut stream, _peer)) = listener.accept() {
            let mut req = [0u8; 512];
            let _ = stream.read(&mut req);
            let body = for_thread.lock().unwrap().clone();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
        }
    });
    thread::sleep(std::time::Duration::from_secs(60));
}
