//! Nightjar for PS5: the payload entry point.
//!
//! Phase 0 proves the pieces the engine needs start on the console (std threads,
//! ring's SystemRandom through ps5-std-rt's getrandom, a rustls client config).
//! Phase 1 (`phase1.rs`) pairs with a Moonlight host, launches an app and runs a
//! counting session.
//!
//! Every line goes to stdout (the ELF loader's socket), to the report served on
//! `http://<ps5-ip>:9955`, and, at the end, to a system toast. On a PC the same
//! binary runs phase 1 only, with `NIGHTJAR_PS5_DIR` pointing at the config folder.

mod phase1;

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use phase1::Say;

#[cfg(target_os = "freebsd")]
use std::io::Read;
#[cfg(target_os = "freebsd")]
use std::net::TcpListener;
#[cfg(target_os = "freebsd")]
use std::thread;

#[cfg(target_os = "freebsd")]
use ps5_std_rt as _;

const CONFIG_DIR: &str = "/data/nightjar";
#[cfg(target_os = "freebsd")]
const REPORT_PORT: u16 = 9955;

#[cfg(target_os = "freebsd")]
#[repr(C)]
struct NotifyRequest {
    useless1: [u8; 45],
    message: [u8; 3075],
}

#[cfg(target_os = "freebsd")]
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

/// Serve the current report to every LAN client until the payload exits.
#[cfg(target_os = "freebsd")]
fn serve(report: Arc<Mutex<String>>) {
    let _ = thread::Builder::new().name("report".into()).spawn(move || {
        let Ok(listener) = TcpListener::bind(("0.0.0.0", REPORT_PORT)) else {
            return;
        };
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            let mut req = [0u8; 512];
            let _ = stream.read(&mut req);
            let body = report.lock().map(|r| r.clone()).unwrap_or_default();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body.as_bytes());
        }
    });
}

/// Phase 0 checks: std threads, ring's SystemRandom, a rustls client config.
#[cfg(target_os = "freebsd")]
fn phase0(say: &Say) {
    use ring::rand::SecureRandom;

    let sum: u64 = (0..1_000_000u64).sum();
    (say)(&format!("std ok: sum={sum}"));

    let rng = ring::rand::SystemRandom::new();
    let mut buf = [0u8; 16];
    match rng.fill(&mut buf) {
        Ok(()) => (say)(&format!(
            "ring SystemRandom ok: {:02x}{:02x}{:02x}{:02x}...",
            buf[0], buf[1], buf[2], buf[3]
        )),
        Err(e) => (say)(&format!("ring SystemRandom FAILED: {e:?}")),
    }

    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let _cfg = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    (say)("rustls client config ok");
}

fn main() {
    let dir = std::env::var_os("NIGHTJAR_PS5_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(CONFIG_DIR));
    let report = Arc::new(Mutex::new(String::new()));
    let say: Say = {
        let report = Arc::clone(&report);
        Arc::new(move |line: &str| {
            let _ = writeln!(std::io::stdout(), "{line}");
            if let Ok(mut r) = report.lock() {
                r.push_str(line);
                r.push('\n');
            }
        })
    };

    (say)(&format!("nightjar-ps5 {} (phase 1)", env!("CARGO_PKG_VERSION")));
    #[cfg(target_os = "freebsd")]
    {
        serve(Arc::clone(&report));
        phase0(&say);
    }

    phase1::run(&dir, &say);

    #[cfg(target_os = "freebsd")]
    {
        if let Ok(r) = report.lock() {
            toast(&r);
        }
        // Leave the report readable on 9955 a little longer before the payload exits.
        thread::sleep(std::time::Duration::from_secs(30));
    }
}
