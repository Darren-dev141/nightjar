//! Nightjar for PS5: the payload entry point.
//!
//! Phase 0 proves the pieces the engine needs start on the console (std threads,
//! ring's SystemRandom through ps5-std-rt's getrandom, a rustls client config).
//! Phase 1 (`phase1.rs`) pairs with a Moonlight host, launches an app and runs a
//! counting session.
//!
//! Output goes to stdout (the ELF loader's socket), to the report served on
//! `http://<ps5-ip>:9955`, and, at the end, to a system toast. On a PC the same
//! binary runs phase 1 only, with `NIGHTJAR_PS5_DIR` pointing at the config folder.
//!
//! Config bootstrap on the PS5: if `<dir>/host.json` is missing, the payload waits
//! (up to 3 minutes) for `POST http://<ps5-ip>:9955/config` with the host.json body,
//! so no file tool on the console is needed during bring-up.
//! ponytail: LAN-open config write; replace with a console UI / USB import in phase 3.

mod phase1;
#[cfg(target_os = "freebsd")]
mod bridge;

#[cfg(target_os = "freebsd")]
mod video;

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use phase1::Say;

#[cfg(target_os = "freebsd")]
use std::io::Read;
#[cfg(target_os = "freebsd")]
use std::net::{TcpListener, TcpStream};
#[cfg(target_os = "freebsd")]
use std::sync::mpsc;
#[cfg(target_os = "freebsd")]
use std::thread;
#[cfg(target_os = "freebsd")]
use std::time::{Duration, Instant};

#[cfg(target_os = "freebsd")]
use ps5_std_rt as _;

const CONFIG_DIR: &str = "/data/nightjar";
#[cfg(target_os = "freebsd")]
const CONFIG_FILE: &str = "host.json";
#[cfg(target_os = "freebsd")]
const REPORT_PORT: u16 = 9955;
#[cfg(target_os = "freebsd")]
const CONFIG_WAIT: Duration = Duration::from_secs(180);

/// What the 9955 server tells the main thread to do.
#[cfg(target_os = "freebsd")]
#[derive(Clone, Copy)]
enum Trigger {
    Config,
    Display,
}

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

#[cfg(target_os = "freebsd")]
fn reply(stream: &mut TcpStream, status: &str, body: &str) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

/// One HTTP request: head text and up to Content-Length body bytes.
#[cfg(target_os = "freebsd")]
fn read_request(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]).into_owned();
            let want = phase1::content_length(&head).unwrap_or(0);
            let mut body = buf[pos + 4..].to_vec();
            while body.len() < want {
                let n = stream.read(&mut chunk).ok()?;
                if n == 0 {
                    break;
                }
                body.extend_from_slice(&chunk[..n]);
            }
            body.truncate(want);
            return Some((head, body));
        }
        if buf.len() > 64 * 1024 {
            return None;
        }
    }
}

/// GET returns the current report. POST /config saves a host.json and wakes the main
/// thread, which then runs phase 1. POST /display runs the VideoOut colour test.
/// Keeps serving until the payload exits.
#[cfg(target_os = "freebsd")]
fn serve(report: Arc<Mutex<String>>, config_path: PathBuf, say: Say, ready: mpsc::Sender<Trigger>) {
    let _ = thread::Builder::new().name("report".into()).spawn(move || {
        let Ok(listener) = TcpListener::bind(("0.0.0.0", REPORT_PORT)) else {
            return;
        };
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            let Some((head, body)) = read_request(&mut stream) else {
                continue;
            };
            if head.starts_with("POST /config") {
                let saved = config_path
                    .parent()
                    .ok_or_else(|| std::io::Error::other("no config dir"))
                    .and_then(|dir| std::fs::create_dir_all(dir))
                    .and_then(|_| std::fs::write(&config_path, &body));
                match saved {
                    Ok(()) => {
                        (say)(&format!("config received: {} bytes", body.len()));
                        reply(&mut stream, "200 OK", "OK\n");
                        let _ = ready.send(Trigger::Config);
                    }
                    Err(e) => reply(&mut stream, "500 Internal Server Error", &format!("{e}\n")),
                }
            } else if head.starts_with("POST /display") {
                (say)("display test requested");
                reply(&mut stream, "200 OK", "OK\n");
                let _ = ready.send(Trigger::Display);
            } else if head.starts_with("POST /put/") {
                // Bring-up file drop: POST /put/data/homebrew/<path> with the file as body.
                // ponytail: LAN-open write, bring-up only; remove when the console UI can do it.
                let target = head
                    .split_whitespace()
                    .nth(1)
                    .and_then(|p| p.strip_prefix("/put/"))
                    .unwrap_or("");
                if !(target.starts_with("data/homebrew/") || target.starts_with("data/nightjar/")) {
                    reply(&mut stream, "403 Forbidden", "only data/homebrew/ or data/nightjar/\n");
                } else {
                    let dst = format!("/{target}");
                    let saved = std::path::Path::new(&dst)
                        .parent()
                        .ok_or_else(|| std::io::Error::other("no parent"))
                        .and_then(std::fs::create_dir_all)
                        .and_then(|_| std::fs::write(&dst, &body));
                    match saved {
                        Ok(()) => {
                            // /data/homebrew app folders are mounted as-is: eboot.bin must carry
                            // the execute bit or Syscore exits EACCES (0x80aa001a), as on exFAT/FTP.
                            #[cfg(unix)]
                            {
                                use std::os::unix::fs::PermissionsExt;
                                let _ = std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o777));
                            }
                            (say)(&format!("put {dst} ({} bytes)", body.len()));
                            reply(&mut stream, "200 OK", "OK\n");
                        }
                        Err(e) => reply(&mut stream, "500 Internal Server Error", &format!("{e}\n")),
                    }
                }
            } else {
                let body = report.lock().map(|r| r.clone()).unwrap_or_default();
                reply(&mut stream, "200 OK", &body);
            }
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
    let ready_rx = {
        let config_path = dir.join(CONFIG_FILE);
        let (ready_tx, ready_rx) = mpsc::channel::<Trigger>();
        serve(Arc::clone(&report), config_path.clone(), Arc::clone(&say), ready_tx);
        let _bridge = bridge::start(&say);
        phase0(&say);
        if !config_path.exists() {
            (say)(&format!(
                "waiting for config: POST host.json to http://<ps5-ip>:{REPORT_PORT}/config or write {}",
                config_path.display()
            ));
            let deadline = Instant::now() + CONFIG_WAIT;
            while !config_path.exists() && Instant::now() < deadline {
                match ready_rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(Trigger::Config) => break,
                    Ok(Trigger::Display) => video::display_test(&say, 8),
                    Err(_) => {}
                }
            }
        }
        ready_rx
    };

    phase1::run(&dir, &say);

    #[cfg(target_os = "freebsd")]
    {
        if let Ok(r) = report.lock() {
            toast(&r);
        }
        // Keep the report, POST /display and the bridge alive a little longer before the
        // payload exits; `/data/nightjar/stay` keeps it up indefinitely for bring-up.
        let stay = if dir.join("stay").exists() {
            Duration::from_secs(24 * 3600)
        } else {
            Duration::from_secs(60)
        };
        let deadline = Instant::now() + stay;
        while Instant::now() < deadline {
            if let Ok(Trigger::Display) = ready_rx.recv_timeout(Duration::from_millis(500)) {
                video::display_test(&say, 8);
            }
        }
    }
}
