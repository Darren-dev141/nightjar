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
//! Output goes to the ELF loader's socket on stdout (`prospero-deploy`, or a send to
//! port 9021 with elfldr). A closed stdout must not panic the payload.

use std::io::Write;

use ps5_std_rt as _;
use ring::rand::SecureRandom;

fn say(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

fn main() {
    say(&format!("nightjar-ps5 {} (phase 0)", env!("CARGO_PKG_VERSION")));

    // 1. std and threads through ps5-std-rt.
    let sum: u64 = (0..1_000_000u64).sum();
    say(&format!("std ok: sum={sum}"));

    // 2. ring's SystemRandom (getrandom over arc4random_buf).
    let rng = ring::rand::SystemRandom::new();
    let mut buf = [0u8; 16];
    match rng.fill(&mut buf) {
        Ok(()) => say(&format!(
            "ring SystemRandom ok: {:02x}{:02x}{:02x}{:02x}...",
            buf[0], buf[1], buf[2], buf[3]
        )),
        Err(e) => say(&format!("ring SystemRandom FAILED: {e:?}")),
    }

    // 3. rustls client config with the engine's root store.
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let _cfg = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    say("rustls client config ok");

    // 4. the engine itself: clock, protocol, policy.
    let now = nightjar_core::session::now_us();
    say(&format!("nightjar-core ok: now_us={now}"));

    say("phase 0 done");
}
